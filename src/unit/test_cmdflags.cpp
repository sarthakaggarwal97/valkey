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

TEST_F(CmdFlagsTest, CommandNameWithEmbeddedNulDoesNotAliasCommand) {
    /* The command tables are keyed by sds, so their comparator must honor the
     * sds length instead of stopping at the first NUL byte the way strcasecmp
     * does. A name carrying an embedded NUL, such as "xread\0grp", must not
     * compare equal to the command whose name is the bytes before the NUL;
     * otherwise it would alias XREAD and be dispatched as a different command. */
    sds lookup = sdsnew("xread");
    void *entry = NULL;
    ASSERT_TRUE(hashtableFind(server.commands, lookup, &entry));
    sdsfree(lookup);
    struct serverCommand *xread = (struct serverCommand *)entry;

    sds aliased = sdscatlen(sdsdup(xread->current_name), "\0grp", 4);
    ASSERT_EQ(sdslen(aliased), sdslen(xread->current_name) + 4);

    EXPECT_EQ(commandSetType.keyCompare(xread->current_name, aliased), 0);
    EXPECT_EQ(originalCommandSetType.keyCompare(xread->fullname, aliased), 0);

    /* The genuine name still compares equal to itself, so lookup keeps working. */
    sds same = sdsdup(xread->current_name);
    EXPECT_NE(commandSetType.keyCompare(xread->current_name, same), 0);
    sdsfree(same);

    sdsfree(aliased);
}

TEST_F(CmdFlagsTest, CommandNameCompareIsCaseInsensitiveOverWholeLength) {
    sds lower = sdsnew("xread");
    sds upper = sdsnew("XREAD");
    EXPECT_NE(commandSetType.keyCompare(lower, upper), 0);
    EXPECT_NE(originalCommandSetType.keyCompare(lower, upper), 0);

    /* The bytes after an embedded NUL are part of the name: two names of the
     * same length that differ only there are different names. */
    sds grp = sdsnewlen("xread\0grp", 9);
    sds upper_grp = sdsnewlen("XREAD\0GRP", 9);
    sds abc = sdsnewlen("xread\0abc", 9);
    EXPECT_NE(commandSetType.keyCompare(grp, upper_grp), 0);
    EXPECT_EQ(commandSetType.keyCompare(grp, abc), 0);
    EXPECT_EQ(originalCommandSetType.keyCompare(grp, abc), 0);

    sdsfree(lower);
    sdsfree(upper);
    sdsfree(grp);
    sdsfree(upper_grp);
    sdsfree(abc);
}
