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


/* Forces every key into the same bucket with the same tag, so that the command
 * table's key comparison callback is exercised directly without depending on
 * the random hash seed. A real server reaches the same comparison by
 * brute-forcing a hash collision for the crafted name. */
static uint64_t cmdFlagsConstantHash(const void *key) {
    (void)key;
    return 0;
}

TEST_F(CmdFlagsTest, TestCommandLookupRejectsEmbeddedNull) {
    /* A command name that carries an embedded NUL must not be accepted as the
     * command whose name equals the bytes before the NUL. The command table is
     * hashed over the full sds length but its names are compared with
     * strcasecmp(), which stops at the NUL, so a 10-byte "xread\0" + 4 bytes can
     * match XREAD and then run as XREADGROUP (selected when sdslen() == 10). */
    struct serverCommand *xread = lookupCommandByCString("xread");
    ASSERT_TRUE(xread != NULL);

    hashtableType collideType = commandSetType;
    collideType.hashFunction = cmdFlagsConstantHash;
    hashtable *commands = hashtableCreate(&collideType);
    ASSERT_TRUE(hashtableAdd(commands, xread));

    char alias_bytes[10] = {'x', 'r', 'e', 'a', 'd', '\0', 'A', 'B', 'C', 'D'};
    sds alias = sdsnewlen(alias_bytes, sizeof(alias_bytes));
    ASSERT_EQ(sdslen(alias), (size_t)10);

    void *found_entry = NULL;
    hashtableFind(commands, alias, &found_entry);

    EXPECT_NE(found_entry, (void *)xread);

    sdsfree(alias);
    hashtableRelease(commands);
}

/* Returns true if looking up the 'len' bytes of 'name' in 'commands' finds 'cmd'. */
static bool cmdFlagsLookupFinds(hashtable *commands, const char *name, size_t len, struct serverCommand *cmd) {
    sds key = sdsnewlen(name, len);
    void *found_entry = NULL;
    hashtableFind(commands, key, &found_entry);
    sdsfree(key);
    return found_entry == (void *)cmd;
}

TEST_F(CmdFlagsTest, TestCommandLookupComparesWholeName) {
    /* Both command tables match a name regardless of case, and only when all
     * of its bytes match, including the ones after a NUL. */
    struct serverCommand cmd = {};
    cmd.fullname = sdsnewlen("ab\0cd", 5);
    cmd.current_name = cmd.fullname;

    hashtableType collideTypes[2] = {commandSetType, originalCommandSetType};
    for (int i = 0; i < 2; i++) {
        collideTypes[i].hashFunction = cmdFlagsConstantHash;
        hashtable *commands = hashtableCreate(&collideTypes[i]);
        ASSERT_TRUE(hashtableAdd(commands, &cmd));

        EXPECT_TRUE(cmdFlagsLookupFinds(commands, "ab\0cd", 5, &cmd));
        EXPECT_TRUE(cmdFlagsLookupFinds(commands, "AB\0CD", 5, &cmd));
        EXPECT_FALSE(cmdFlagsLookupFinds(commands, "ab\0cx", 5, &cmd));
        EXPECT_FALSE(cmdFlagsLookupFinds(commands, "ab", 2, &cmd));
        EXPECT_FALSE(cmdFlagsLookupFinds(commands, "ab\0cde", 6, &cmd));

        hashtableRelease(commands);
    }

    sdsfree(cmd.fullname);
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
