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

TEST_F(CmdFlagsTest, CommandNameMatchIsBinarySafe) {
    /* The command table hashes the whole key but must compare the whole key as
     * well. A name that matches a real command up to an embedded NUL byte and
     * then differs must not be treated as that command: otherwise a request
     * such as a 10-byte "xread\0...." passes the ACL and flag checks of XREAD
     * while xreadCommand() runs the XREADGROUP branch, which it selects purely
     * from the 10-byte argv[0] length. */
    sds real_name = NULL;
    hashtableIterator iter;
    hashtableInitIterator(&iter, server.commands, 0);
    struct serverCommand *c;
    while (hashtableNext(&iter, (void **)&c)) {
        if (strcmp(c->declared_name, "xread") == 0) {
            real_name = c->current_name;
            break;
        }
    }
    hashtableCleanupIterator(&iter);
    ASSERT_TRUE(real_name != NULL);

    /* "xread" (5 bytes) + NUL + four more bytes = 10 bytes. strcasecmp stops at
     * the NUL and reports a match; a length-aware compare must not. */
    sds aliased = sdsnewlen("xread\0grpx", 10);
    EXPECT_EQ(commandSetType.keyCompare(aliased, real_name), 0);
    sdsfree(aliased);
}

TEST_F(CmdFlagsTest, CommandNameMatchComparesWholeName) {
    /* Both command tables match names case-insensitively and over the whole
     * length of the name, including the bytes after an embedded NUL byte. */
    hashtableType *types[] = {&commandSetType, &originalCommandSetType};
    sds name = sdsnew("xread");
    sds upper = sdsnew("XREAD");
    sds longer = sdsnewlen("xread\0grpx", 10);
    sds nul = sdsnewlen("xr\0ad", 5);
    sds nul_upper = sdsnewlen("XR\0AD", 5);
    sds nul_other = sdsnewlen("xr\0bd", 5);

    for (int i = 0; i < 2; i++) {
        EXPECT_NE(types[i]->keyCompare(upper, name), 0);
        EXPECT_NE(types[i]->keyCompare(nul_upper, nul), 0);
        EXPECT_EQ(types[i]->keyCompare(longer, name), 0);
        EXPECT_EQ(types[i]->keyCompare(name, longer), 0);
        EXPECT_EQ(types[i]->keyCompare(nul_other, nul), 0);
    }

    sdsfree(name);
    sdsfree(upper);
    sdsfree(longer);
    sdsfree(nul);
    sdsfree(nul_upper);
    sdsfree(nul_other);
}
