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


TEST_F(CmdFlagsTest, CommandNameWithEmbeddedNullDoesNotAlias) {
    /* Command names are hashed over the whole sds but must be matched as whole
     * strings. A name that equals a command only up to an embedded NUL byte,
     * and is longer, is a different name and must not be accepted as that
     * command. Here "xread\0\0\0\0\0" has the bytes of "xread" followed by NULs
     * and a length of 10, the length that makes xreadCommand() take the
     * XREADGROUP branch, so matching it as xread would run XREADGROUP. */
    sds real = sdsnew("xread");
    sds aliased = sdsnewlen("xread\0\0\0\0\0", 10);
    EXPECT_EQ(sdslen(real), (size_t)5);
    EXPECT_EQ(sdslen(aliased), (size_t)10);

    EXPECT_FALSE(commandSetType.keyCompare(real, aliased));
    EXPECT_FALSE(originalCommandSetType.keyCompare(real, aliased));

    sdsfree(real);
    sdsfree(aliased);
}

TEST_F(CmdFlagsTest, RenamedCommandNameWithEmbeddedNullDoesNotAliasSameLength) {
    /* rename-command takes a quoted name, so "xr\x00ad" in the config file
     * stores a current_name that holds a NUL byte. That name is hashed over
     * all five bytes, so another five byte name that differs only after the
     * NUL is a different name and must not find the renamed command. */
    sds renamed = sdsnewlen("xr\0ad", 5);
    sds exact = sdsnewlen("xr\0ad", 5);
    sds other = sdsnewlen("xr\0zz", 5);

    EXPECT_TRUE(commandSetType.keyCompare(renamed, exact));
    EXPECT_FALSE(commandSetType.keyCompare(renamed, other));

    /* The same through a lookup in a command table that holds the renamed
     * command. A lookup compares two names only when their hashes collide, so
     * try every name that differs in the two bytes after the NUL. */
    struct serverCommand cmd;
    memset(&cmd, 0, sizeof(cmd));
    cmd.current_name = renamed;
    hashtable *commands = hashtableCreate(&commandSetType);
    ASSERT_TRUE(hashtableAdd(commands, &cmd));

    void *found = NULL;
    EXPECT_TRUE(hashtableFind(commands, exact, &found));
    EXPECT_EQ(found, (void *)&cmd);

    int aliases = 0;
    for (int a = 0; a < 256; a++) {
        for (int b = 0; b < 256; b++) {
            /* "ad" in either case is the renamed command's own name. */
            if ((a == 'a' || a == 'A') && (b == 'd' || b == 'D')) continue;
            other[3] = (char)a;
            other[4] = (char)b;
            if (hashtableFind(commands, other, &found)) aliases++;
        }
    }
    EXPECT_EQ(aliases, 0);

    hashtableRelease(commands);
    sdsfree(renamed);
    sdsfree(exact);
    sdsfree(other);
}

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
