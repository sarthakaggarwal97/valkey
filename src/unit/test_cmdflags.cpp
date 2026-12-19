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

TEST_F(CmdFlagsTest, CommandNameWithEmbeddedNulDoesNotAliasPrefix) {
    /* The command table hashes the whole sds of the name but must not treat a
     * name whose bytes contain an embedded NUL as equal to the command named
     * by its NUL-truncated prefix. Comparing with strcasecmp alone stops at
     * the first NUL, so a 10-byte "XREAD\0\0\0\0\0" would compare equal to the
     * 5-byte "xread" and run as that command (and, being 10 bytes, as
     * XREADGROUP). The comparator must reject it by length. */
    sds aliased = sdsnewlen("XREAD\0\0\0\0\0", 10);
    sds real = sdsnew("xread");
    EXPECT_FALSE(commandSetType.keyCompare(aliased, real));

    /* A genuine case-insensitive match of equal length must still compare equal. */
    sds upper = sdsnew("XREAD");
    EXPECT_TRUE(commandSetType.keyCompare(upper, real));

    sdsfree(aliased);
    sdsfree(real);
    sdsfree(upper);
}

TEST_F(CmdFlagsTest, OriginalCommandNameWithEmbeddedNulDoesNotAliasPrefix) {
    /* The table of original command names is hashed the same way and is what
     * lookupCommandOrOriginal falls back to, so it must reject the same name. */
    sds aliased = sdsnewlen("XREAD\0\0\0\0\0", 10);
    sds real = sdsnew("xread");
    EXPECT_FALSE(originalCommandSetType.keyCompare(aliased, real));

    sds upper = sdsnew("XREAD");
    EXPECT_TRUE(originalCommandSetType.keyCompare(upper, real));

    sdsfree(aliased);
    sdsfree(real);
    sdsfree(upper);
}
