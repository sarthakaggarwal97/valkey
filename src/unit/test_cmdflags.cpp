/*
 * Copyright (c) Valkey Contributors
 * All rights reserved.
 * SPDX-License-Identifier: BSD-3-Clause
 */

#include "generated_wrappers.hpp"

#include <cstdint>
#include <cstring>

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

TEST_F(CmdFlagsTest, TestLookupRejectsEmbeddedNulName) {
    /* The command table hashes the full sds length of a command name. A lookup
     * must treat an embedded NUL byte as part of the name, so a name like
     * "xread\0...." must not match the command named by its prefix even when it
     * lands in the same bucket position as that command. */

    /* A fixed hash seed makes the single-bucket table and the crafted name
     * deterministic across runs. */
    uint8_t seed[16] = {0};
    hashtableSetHashFunctionSeed(seed);

    hashtable *commands = hashtableCreate(&commandSetType);

    struct serverCommand cmd;
    memset(&cmd, 0, sizeof(cmd));
    cmd.fullname = sdsnew("xread");
    cmd.current_name = cmd.fullname;
    ASSERT_TRUE(hashtableAdd(commands, &cmd));

    /* With one entry the table has a single bucket, so every key maps to it and
     * only the stored hash tag (the top 8 bits) gates the key comparison. Build
     * "xread\0" plus four bytes whose tag equals the stored name's, so the
     * lookup reaches the comparison instead of being filtered out by the tag. */
    uint8_t target_tag = (uint8_t)(dictSdsCaseHash(cmd.current_name) >> 56);
    sds attack = NULL;
    for (uint32_t i = 0; i < 1000000; i++) {
        sds name = sdsnewlen("xread", 5);
        name = sdscatlen(name, "\0", 1);
        name = sdscatlen(name, &i, sizeof(i));
        if ((uint8_t)(dictSdsCaseHash(name) >> 56) == target_tag) {
            attack = name;
            break;
        }
        sdsfree(name);
    }
    ASSERT_TRUE(attack != NULL);
    ASSERT_EQ(sdslen(attack), (size_t)10);

    void *found = NULL;
    EXPECT_FALSE(hashtableFind(commands, attack, &found));

    sdsfree(attack);
    sdsfree(cmd.fullname);
    hashtableRelease(commands);
}

TEST_F(CmdFlagsTest, TestConfigLookupRejectsEmbeddedNulName) {
    /* The config table is a dict of sdsHashDictType, which hashes the full sds
     * length of a config name, like the command table does for a command name.
     * A lookup must treat an embedded NUL byte as part of the name, so a name
     * like "maxmemory\0...." must not match the config named by its prefix. */
    dict *configs = dictCreate(&sdsHashDictType);

    /* The dict owns the name and the value, and frees them when released. */
    sds stored = sdsnew("maxmemory");
    ASSERT_EQ(dictAdd(configs, stored, zmalloc(1)), DICT_OK);

    /* The name itself is found whatever its case. */
    sds upper = sdsnew("MAXMEMORY");
    EXPECT_TRUE(dictFind(configs, upper) != NULL);
    sdsfree(upper);

    /* A lookup reaches the key comparison only when the hash of the name lands
     * on the position of the stored name, which happens for about one name in
     * 256 in a table with one entry. Try enough names of the form
     * "maxmemory\0" plus four bytes for many of them to get there: none of them
     * may be found. */
    int aliased = 0;
    for (uint32_t i = 0; i < 100000; i++) {
        sds name = sdsnewlen("maxmemory", 9);
        name = sdscatlen(name, "\0", 1);
        name = sdscatlen(name, &i, sizeof(i));
        if (dictFind(configs, name) != NULL) aliased++;
        sdsfree(name);
    }
    EXPECT_EQ(aliased, 0);

    dictRelease(configs);
}
