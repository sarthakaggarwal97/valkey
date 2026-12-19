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

/* Hash function that always returns the same value. It forces every key into
 * the same bucket so that the command table's key comparison is always
 * exercised, mirroring the hash collision a crafted command name needs in order
 * to land on a real command's bucket and tag. */
static uint64_t constantHash(const void *key) {
    (void)key;
    return 0;
}

/* The command table hashes the whole command name (dictSdsCaseHash over
 * sdslen() bytes) but compared it as a C string (strcasecmp, which stops at the
 * first NUL). A name such as "xread\0junk" therefore matched the command
 * "xread" whenever their hashes collided. Command names are matched in full, so
 * a name carrying an embedded NUL byte must not resolve to its NUL-truncated
 * prefix. */
TEST_F(CmdFlagsTest, TestEmbeddedNulByteDoesNotAliasCommand) {
    struct serverCommand *xread = lookupCommandByCString("xread");
    ASSERT_TRUE(xread != NULL);

    hashtableType forcedCollisionType = commandSetType;
    forcedCollisionType.hashFunction = constantHash;
    hashtable *ht = hashtableCreate(&forcedCollisionType);
    EXPECT_TRUE(hashtableAdd(ht, xread));

    /* The real command name still resolves, even though every key shares a
     * bucket. */
    sds name = sdsnew("xread");
    void *entry = NULL;
    EXPECT_TRUE(hashtableFind(ht, name, &entry));
    EXPECT_EQ(entry, (void *)xread);

    /* "xread\0" plus four bytes must not alias "xread". */
    sds alias = sdsnewlen("xread\0"
                          "junk",
                          10);
    void *aliased = NULL;
    bool found = hashtableFind(ht, alias, &aliased);
    EXPECT_FALSE(found) << "a command name with an embedded NUL byte resolved to its prefix command";

    sdsfree(name);
    sdsfree(alias);
    hashtableRelease(ht);
}

/* The table of original command names, which rename-command leaves untouched,
 * matches names the same way as the command table. */
TEST_F(CmdFlagsTest, TestEmbeddedNulByteDoesNotAliasOriginalCommand) {
    struct serverCommand *xread = lookupCommandByCString("xread");
    ASSERT_TRUE(xread != NULL);

    hashtableType forcedCollisionType = originalCommandSetType;
    forcedCollisionType.hashFunction = constantHash;
    hashtable *ht = hashtableCreate(&forcedCollisionType);
    EXPECT_TRUE(hashtableAdd(ht, xread));

    /* Names of the same length still match case-insensitively. */
    sds name = sdsnew("XREAD");
    void *entry = NULL;
    EXPECT_TRUE(hashtableFind(ht, name, &entry));
    EXPECT_EQ(entry, (void *)xread);

    sds alias = sdsnewlen("XREAD\0junk", 10);
    void *aliased = NULL;
    bool found = hashtableFind(ht, alias, &aliased);
    EXPECT_FALSE(found) << "a command name with an embedded NUL byte resolved to its prefix command";

    sdsfree(name);
    sdsfree(alias);
    hashtableRelease(ht);
}

/* rename-command takes the new name from the config file, where sdssplitargs()
 * decodes "\x00", so a command can be stored under a name that holds a NUL
 * byte. Every byte of a name is hashed, so a name that differs only after the
 * NUL byte is another name and must not resolve to the renamed command. */
TEST_F(CmdFlagsTest, TestRenamedCommandNameWithNulByteIsMatchedInFull) {
    struct serverCommand *xread = lookupCommandByCString("xread");
    ASSERT_TRUE(xread != NULL);

    /* The config line, split the way the config file loader splits it. */
    int argc = 0;
    sds *argv = sdssplitargs("rename-command xread \"xr\\x00ad\"", &argc);
    ASSERT_TRUE(argv != NULL);
    ASSERT_EQ(argc, 3);
    ASSERT_EQ(sdslen(argv[2]), (size_t)5);
    ASSERT_EQ(memcmp(argv[2], "xr\0ad", 5), 0);

    /* Rename the command the way the rename-command directive does. */
    sds original_name = xread->current_name;
    xread->current_name = sdsdup(argv[2]);

    hashtableType forcedCollisionType = commandSetType;
    forcedCollisionType.hashFunction = constantHash;
    hashtable *ht = hashtableCreate(&forcedCollisionType);
    EXPECT_TRUE(hashtableAdd(ht, xread));

    /* The new name resolves. */
    void *entry = NULL;
    EXPECT_TRUE(hashtableFind(ht, argv[2], &entry));
    EXPECT_EQ(entry, (void *)xread);

    /* Same length and same bytes up to the NUL, other bytes after it. */
    sds alias = sdsnewlen("xr\0zz", 5);
    void *aliased = NULL;
    bool found = hashtableFind(ht, alias, &aliased);
    EXPECT_FALSE(found) << "a name that differs from a renamed command's name after a NUL byte resolved to it";

    sdsfree(alias);
    hashtableRelease(ht);
    sdsfree(xread->current_name);
    xread->current_name = original_name;
    sdsfreesplitres(argv, argc);
}

/* With the command table's own hash function, a renamed command's name matches
 * case-insensitively after a NUL byte too. */
TEST_F(CmdFlagsTest, TestRenamedCommandNameWithNulByteIsCaseInsensitive) {
    struct serverCommand *xread = lookupCommandByCString("xread");
    ASSERT_TRUE(xread != NULL);

    sds original_name = xread->current_name;
    xread->current_name = sdsnewlen("xr\0ad", 5);

    hashtable *ht = hashtableCreate(&commandSetType);
    EXPECT_TRUE(hashtableAdd(ht, xread));

    sds name = sdsnewlen("XR\0AD", 5);
    void *entry = NULL;
    EXPECT_TRUE(hashtableFind(ht, name, &entry));
    EXPECT_EQ(entry, (void *)xread);

    sdsfree(name);
    hashtableRelease(ht);
    sdsfree(xread->current_name);
    xread->current_name = original_name;
}
