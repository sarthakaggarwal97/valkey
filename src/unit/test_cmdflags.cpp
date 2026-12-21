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

TEST_F(CmdFlagsTest, EmbeddedNulDoesNotAliasCommandName) {
    /* The command table hashes a name over its full sds length but compares
     * names with strcasecmp, which stops at the first NUL byte. A name such as
     * "xread\0xxxx" must not be treated as the command "xread": keys the table
     * considers equal must hash the same, or an embedded NUL aliases a command
     * to its NUL-free prefix. */
    char buf[] = {'x', 'r', 'e', 'a', 'd', '\0', 'x', 'x', 'x', 'x'};
    sds name = sdsnew("xread");
    sds aliased = sdsnewlen(buf, sizeof(buf));

    EXPECT_FALSE(commandSetType.keyCompare(name, aliased));
    EXPECT_FALSE(originalCommandSetType.keyCompare(name, aliased));

    sdsfree(name);
    sdsfree(aliased);
}

TEST_F(CmdFlagsTest, CommandNameCompareIgnoresCaseOverFullLength) {
    char buf_lower[] = {'x', 'r', 'e', 'a', 'd', '\0', 'a', 'b', 'c', 'd'};
    char buf_upper[] = {'X', 'R', 'E', 'A', 'D', '\0', 'A', 'B', 'C', 'D'};
    char buf_other[] = {'x', 'r', 'e', 'a', 'd', '\0', 'w', 'x', 'y', 'z'};
    sds lower = sdsnew("xreadgroup");
    sds upper = sdsnew("XReadGroup");
    sds nul_lower = sdsnewlen(buf_lower, sizeof(buf_lower));
    sds nul_upper = sdsnewlen(buf_upper, sizeof(buf_upper));
    sds nul_other = sdsnewlen(buf_other, sizeof(buf_other));

    EXPECT_TRUE(commandSetType.keyCompare(lower, upper));
    EXPECT_TRUE(originalCommandSetType.keyCompare(lower, upper));

    /* The bytes after an embedded NUL are part of the name, as they are part
     * of what is hashed. */
    EXPECT_TRUE(commandSetType.keyCompare(nul_lower, nul_upper));
    EXPECT_TRUE(originalCommandSetType.keyCompare(nul_lower, nul_upper));
    EXPECT_FALSE(commandSetType.keyCompare(nul_lower, nul_other));
    EXPECT_FALSE(originalCommandSetType.keyCompare(nul_lower, nul_other));
    EXPECT_FALSE(commandSetType.keyCompare(lower, nul_lower));
    EXPECT_FALSE(originalCommandSetType.keyCompare(lower, nul_lower));

    sdsfree(lower);
    sdsfree(upper);
    sdsfree(nul_lower);
    sdsfree(nul_upper);
    sdsfree(nul_other);
}
