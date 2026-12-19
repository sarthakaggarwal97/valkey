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

TEST_F(CmdFlagsTest, CommandNameLookupRejectsEmbeddedNul) {
    /* The command table hashes the full sds length of a name but compared names
     * with strcasecmp, which stops at the first NUL. A 10-byte "xread\0\0\0\0\0"
     * must not be treated as the command "xread" (it would otherwise run as
     * XREADGROUP, which keys off a 10-byte name). */
    sds name = sdsnew("xread");
    sds aliased = sdsnewlen("xread\0\0\0\0\0", 10);
    EXPECT_FALSE(commandSetType.keyCompare(name, aliased));
    sdsfree(name);
    sdsfree(aliased);
}

TEST_F(CmdFlagsTest, CommandNameLookupComparesWholeNameIgnoringCase) {
    sds name = sdsnew("xread");
    sds upper = sdsnew("XREAD");
    sds aliased = sdsnewlen("xread\0\0\0\0\0", 10);
    /* Same length as 'aliased', differs only after the embedded NUL. */
    sds other = sdsnewlen("xread\0\0\0\0x", 10);

    hashtableType *types[] = {&commandSetType, &originalCommandSetType};
    for (int i = 0; i < 2; i++) {
        EXPECT_TRUE(types[i]->keyCompare(name, upper));
        EXPECT_FALSE(types[i]->keyCompare(name, aliased));
        EXPECT_FALSE(types[i]->keyCompare(aliased, name));
        EXPECT_FALSE(types[i]->keyCompare(aliased, other));
    }

    struct serverCommand *cmd = lookupCommandBySds(upper);
    EXPECT_TRUE(cmd != NULL);
    if (cmd) {
        EXPECT_STREQ(cmd->declared_name, "xread");
    }
    EXPECT_TRUE(lookupCommandBySds(aliased) == NULL);

    sdsfree(name);
    sdsfree(upper);
    sdsfree(aliased);
    sdsfree(other);
}
