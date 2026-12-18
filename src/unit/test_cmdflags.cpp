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

TEST_F(CmdFlagsTest, TestCommandNameNulByteDoesNotAlias) {
    /* The command tables hash the full sds length but must not treat a name
     * with an embedded NUL byte as the command whose name is its NUL-terminated
     * prefix. Otherwise "xread\0\0\0\0\0" (length 10) could run as xread, and
     * because its length is 10 xreadCommand() would take the XREADGROUP branch,
     * bypassing the ACL check made against xread. */
    char aliased_name[10];
    memset(aliased_name, 0, sizeof(aliased_name));
    memcpy(aliased_name, "xread", 5);

    sds real = sdsnew("xread");
    sds aliased = sdsnewlen(aliased_name, sizeof(aliased_name));

    /* Sanity: an exact name still matches in both tables. */
    EXPECT_NE(commandSetType.keyCompare(real, real), 0);
    EXPECT_NE(originalCommandSetType.keyCompare(real, real), 0);

    /* The NUL-padded name must not match the real command in either table. */
    EXPECT_EQ(commandSetType.keyCompare(real, aliased), 0);
    EXPECT_EQ(originalCommandSetType.keyCompare(real, aliased), 0);

    sdsfree(real);
    sdsfree(aliased);
}
