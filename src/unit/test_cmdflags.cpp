/*
 * Copyright (c) Valkey Contributors
 * All rights reserved.
 * SPDX-License-Identifier: BSD-3-Clause
 */

#include "generated_wrappers.hpp"

extern "C" {
#include "server.h"
}
extern hashtableType commandSetType;
extern hashtableType originalCommandSetType;


class CmdFlagsTest : public ::testing::Test {
  protected:
    void SetUp() override {
        server.commands = hashtableCreate(&commandSetType);
        server.orig_commands = hashtableCreate(&originalCommandSetType);
        populateCommandTable();
    }
};


TEST_F(CmdFlagsTest, TestWriteFirstkeyOnly) {
    /* Each command with this flag is explicitly listed here to ensure:
     *   - new commands are not mistakenly detected as write firstkey only
     *   - commands which should be write firstkey only are detected. */
    const char *const writeFirstkeyCommands[] = {
        "bitop", "geosearchstore", "pfmerge", "sdiffstore", "sinterstore",
        "sunionstore", "zdiffstore", "zinterstore", "zrangestore", "zunionstore"};
    int expectedCount = sizeof(writeFirstkeyCommands) / sizeof(char *);

    int count = 0;

    hashtableIterator iter;
    hashtableInitIterator(&iter, server.commands, 0);
    struct serverCommand *c;
    while (hashtableNext(&iter, (void **)&c)) {
        if (c->flags & CMD_WRITE_FIRSTKEY_ONLY) {
            count++;
            bool found = false;
            for (int i = 0; i < expectedCount; i++) {
                if (strcmp(c->declared_name, writeFirstkeyCommands[i]) == 0) {
                    found = true;
                    break;
                }
            }
            EXPECT_TRUE(found);
        }
    }
    hashtableCleanupIterator(&iter);

    EXPECT_EQ(count, expectedCount);
}

TEST_F(CmdFlagsTest, CommandTableCompareRejectsEmbeddedNul) {
    /* The command table hashes the full sds length of the looked-up name but
     * its comparator must not stop at an embedded NUL byte. A name such as
     * "xread\0junk" must not be considered equal to "xread": otherwise a
     * 10-byte alias that passes XREAD's ACL and arity checks reaches
     * xreadCommand() and runs as XREADGROUP. */
    sds name = sdsnew("xread");
    sds upper = sdsnew("XREAD");
    sds aliased = sdsnewlen("xread\0junk", 10); /* "xread" + NUL + "junk" */

    /* Case-insensitive equality for real command names must still hold. */
    EXPECT_TRUE(commandSetType.keyCompare(name, upper));

    /* The NUL-embedded alias differs in length and must compare unequal. */
    EXPECT_FALSE(commandSetType.keyCompare(name, aliased));

    sdsfree(name);
    sdsfree(upper);
    sdsfree(aliased);
}

TEST_F(CmdFlagsTest, OriginalCommandTableCompareRejectsEmbeddedNul) {
    /* ACL rules and rewritten command vectors look names up in the table of
     * original command names, which hashes the full sds length as well. */
    sds name = sdsnew("xread");
    sds upper = sdsnew("XREAD");
    sds aliased = sdsnewlen("xread\0junk", 10);

    EXPECT_TRUE(originalCommandSetType.keyCompare(name, upper));
    EXPECT_FALSE(originalCommandSetType.keyCompare(name, aliased));
    EXPECT_FALSE(originalCommandSetType.keyCompare(aliased, name));

    sdsfree(name);
    sdsfree(upper);
    sdsfree(aliased);
}
