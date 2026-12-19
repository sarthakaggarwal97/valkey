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

TEST_F(CmdFlagsTest, TestCommandNameWithEmbeddedNulIsNotAliased) {
    /* The command set hashes names over their full sds length, so a name with
     * an embedded NUL byte must not be treated as equal to a command whose name
     * is just the prefix before the NUL (e.g. "xread\0group" aliasing "xread").
     * The key comparison therefore has to be length-aware, not a strcasecmp()
     * that stops at the first NUL. */
    sds name = sdsnew("xread");
    sds aliased = sdsnewlen("xread\0group", 11);

    EXPECT_EQ(commandSetType.keyCompare(name, aliased), 0);
    EXPECT_EQ(originalCommandSetType.keyCompare(name, aliased), 0);

    sdsfree(name);
    sdsfree(aliased);
}

TEST_F(CmdFlagsTest, TestCommandNameCompareIsCaseInsensitive) {
    /* Names are compared without regard to case over their full sds length,
     * including the bytes that follow an embedded NUL byte. */
    sds name = sdsnewlen("xread\0group", 11);
    sds upper = sdsnewlen("XREAD\0GROUP", 11);
    sds other = sdsnewlen("xread\0croup", 11);

    EXPECT_EQ(commandSetType.keyCompare(name, upper), 1);
    EXPECT_EQ(originalCommandSetType.keyCompare(name, upper), 1);
    EXPECT_EQ(commandSetType.keyCompare(name, other), 0);
    EXPECT_EQ(originalCommandSetType.keyCompare(name, other), 0);

    sdsfree(name);
    sdsfree(upper);
    sdsfree(other);
}
