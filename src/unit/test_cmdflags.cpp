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


TEST_F(CmdFlagsTest, CommandTableRejectsEmbeddedNulAlias) {
    /* The command table hashes a name over its whole sds length but compares
     * names with strcasecmp(), which stops at the first NUL. A name such as
     * "xread\0group" then compares equal to "xread", so a crafted argv[0] can be
     * dispatched as a different command than the one its bytes name. The table's
     * key comparison must treat a longer name that shares a command's
     * NUL-terminated prefix as a different key, while still matching names
     * case-insensitively. */
    sds name = sdsnew("xread");
    sds upper = sdsnew("XREAD");
    sds alias = sdsnewlen("xread\0group", 11);

    /* The same name, in any case, is still a match. */
    EXPECT_TRUE(commandSetType.keyCompare(name, name));
    EXPECT_TRUE(commandSetType.keyCompare(name, upper));
    EXPECT_TRUE(originalCommandSetType.keyCompare(name, upper));

    /* A longer name with an embedded NUL after the prefix is not a match. */
    EXPECT_FALSE(commandSetType.keyCompare(name, alias));
    EXPECT_FALSE(commandSetType.keyCompare(alias, name));
    EXPECT_FALSE(originalCommandSetType.keyCompare(name, alias));

    sdsfree(name);
    sdsfree(upper);
    sdsfree(alias);
}


TEST_F(CmdFlagsTest, CommandTableRejectsSameLengthNameDifferingAfterNul) {
    /* rename-command reads the new name from the config file, where a quoted
     * "\x00" is a NUL byte, so a command's current name can hold one. The table
     * hashes every byte of a name, so its key comparison must tell apart two
     * names of the same length that differ only after the NUL. */
    sds renamed = sdsnewlen("xread\0aaaa", 10);
    sds same = sdsnewlen("xread\0aaaa", 10);
    sds other = sdsnewlen("xread\0bbbb", 10);

    /* The same bytes are still a match. */
    EXPECT_TRUE(commandSetType.keyCompare(renamed, same));

    /* A name that differs after the NUL is not a match. */
    EXPECT_FALSE(commandSetType.keyCompare(renamed, other));
    EXPECT_FALSE(commandSetType.keyCompare(other, renamed));

    sdsfree(renamed);
    sdsfree(same);
    sdsfree(other);
}


TEST_F(CmdFlagsTest, RenamedCommandWithNulIsNotFoundByOtherNames) {
    /* Rename SET to a name with an embedded NUL the way rename-command does,
     * then look up other names of the same length that share its prefix up to
     * the NUL. Enough of them are tried that some select the command's bucket
     * and hash tag, where only the key comparison can tell them apart. None of
     * them is the command's name, so none may find it. */
    struct serverCommand *cmd = lookupCommandByCString("set");
    ASSERT_TRUE(cmd != NULL);
    ASSERT_TRUE(hashtableDelete(server.commands, cmd->fullname));
    cmd->current_name = sdsnewlen("set\0-name", 9);
    ASSERT_TRUE(hashtableAdd(server.commands, cmd));

    /* The new name finds the command and the old one does not. */
    void *entry = NULL;
    EXPECT_TRUE(hashtableFind(server.commands, cmd->current_name, &entry));
    EXPECT_TRUE(entry == (void *)cmd);
    EXPECT_FALSE(hashtableFind(server.commands, cmd->fullname, &entry));

    /* "set\0" and five letters from 'a' to 'p': never the new name, which has
     * a '-' after the NUL. The loop stops at the first name that is found. */
    sds probe = sdsnewlen("set\0aaaaa", 9);
    int aliases = 0;
    for (unsigned int i = 0; i < (1u << 20) && aliases == 0; i++) {
        for (int j = 0; j < 5; j++) probe[4 + j] = (char)('a' + ((i >> (4 * j)) & 15));
        if (hashtableFind(server.commands, probe, &entry)) aliases++;
    }
    EXPECT_EQ(aliases, 0);
    EXPECT_TRUE(lookupCommandBySds(probe) == NULL);

    /* Give SET its name back. */
    sdsfree(probe);
    EXPECT_TRUE(hashtableDelete(server.commands, cmd->current_name));
    sdsfree(cmd->current_name);
    cmd->current_name = cmd->fullname;
    EXPECT_TRUE(hashtableAdd(server.commands, cmd));
}
