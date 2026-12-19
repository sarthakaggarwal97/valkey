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

TEST_F(CmdFlagsTest, CommandNameCompareIsBinarySafe) {
    /* The command table hashes a name over its whole sds (dictSdsCaseHash) but
     * compared names with strcasecmp(), which stops at the first NUL. A name
     * equal to a command's prefix but carrying an embedded NUL and extra bytes
     * is a different, longer key, so it must not compare equal to the command
     * it would otherwise alias whenever their hashes collide. */
    sds name = sdsnew("xread");
    sds mixed_case = sdsnew("XREAD");
    sds embedded_nul = sdsnewlen("xread\0grp", 9);

    /* Case-insensitive match of two equal-length names still holds. */
    EXPECT_TRUE(commandSetType.keyCompare(name, mixed_case));
    EXPECT_TRUE(originalCommandSetType.keyCompare(name, mixed_case));

    /* A name with an embedded NUL is longer and must not alias "xread". */
    EXPECT_EQ(sdslen(embedded_nul), (size_t)9);
    EXPECT_FALSE(commandSetType.keyCompare(name, embedded_nul));
    EXPECT_FALSE(commandSetType.keyCompare(embedded_nul, name));
    EXPECT_FALSE(originalCommandSetType.keyCompare(name, embedded_nul));
    EXPECT_FALSE(originalCommandSetType.keyCompare(embedded_nul, name));

    sdsfree(name);
    sdsfree(mixed_case);
    sdsfree(embedded_nul);
}

TEST_F(CmdFlagsTest, CommandNameCompareSeesBytesAfterEmbeddedNul) {
    /* rename-command takes a new name with an embedded NUL, written "\x00" in
     * the config file, and the table hashes all of its bytes. Names of the same
     * length that differ only after the NUL are different keys. */
    sds renamed = sdsnewlen("xread\0aaaa", 10);
    sds same = sdsnewlen("xread\0aaaa", 10);
    sds other = sdsnewlen("xread\0bbbb", 10);

    EXPECT_EQ(sdslen(renamed), sdslen(other));
    EXPECT_TRUE(commandSetType.keyCompare(renamed, same));
    EXPECT_FALSE(commandSetType.keyCompare(renamed, other));
    EXPECT_FALSE(commandSetType.keyCompare(other, renamed));

    sdsfree(renamed);
    sdsfree(same);
    sdsfree(other);
}

TEST_F(CmdFlagsTest, RenamedCommandWithEmbeddedNulHasNoOtherName) {
    /* What config.c does for: rename-command flushall "fa\x00zzzzzzzz" */
    sds old_name = sdsnew("flushall");
    sds new_name = sdsnewlen("fa\0zzzzzzzz", 11);
    void *entry = NULL;
    ASSERT_TRUE(hashtableFind(server.commands, old_name, &entry));
    struct serverCommand *cmd = (struct serverCommand *)entry;
    ASSERT_TRUE(hashtableDelete(server.commands, old_name));
    cmd->current_name = new_name;
    ASSERT_TRUE(hashtableAdd(server.commands, cmd));

    /* The command answers to its new name. */
    entry = NULL;
    EXPECT_TRUE(hashtableFind(server.commands, new_name, &entry));
    EXPECT_TRUE(entry == (void *)cmd);

    /* Each probe has the new name's length and its bytes up to the NUL, then
     * eight hex digits, so none is the new name. About one in 2^14 lands on the
     * command's bucket and hash tag, where only the key compare can reject it. */
    const char *hexdigits = "0123456789abcdef";
    sds probe = sdsdup(new_name);
    int aliases = 0;
    for (unsigned int i = 0; i < 1000000u && aliases == 0; i++) {
        for (int j = 0; j < 8; j++) probe[3 + j] = hexdigits[(i >> (4 * j)) & 0xf];
        entry = NULL;
        if (hashtableFind(server.commands, probe, &entry)) aliases++;
    }
    EXPECT_EQ(aliases, 0);

    /* Undo the rename. */
    EXPECT_TRUE(hashtableDelete(server.commands, new_name));
    cmd->current_name = cmd->fullname;
    EXPECT_TRUE(hashtableAdd(server.commands, cmd));

    sdsfree(probe);
    sdsfree(new_name);
    sdsfree(old_name);
}
