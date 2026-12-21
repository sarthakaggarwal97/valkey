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

TEST_F(CmdFlagsTest, CommandLookupRejectsEmbeddedNullAlias) {
    /* XREAD (5 bytes) and XREADGROUP (10 bytes) share xreadCommand(), which
     * takes the XREADGROUP branch purely because argv[0] is 10 bytes long. The
     * command table hashes the full sds (dictSdsCaseHash) but compared keys
     * with strcasecmp(), which stops at the first NUL, so a crafted 10-byte
     * name "xread\0" + 4 bytes is matched as XREAD whenever its hash lands in
     * xread's bucket and tag. That lets a user allowed XREAD but not XREADGROUP
     * run XREADGROUP. The lookup must compare the full name length so a crafted
     * alias never resolves to XREAD. */
    ASSERT_FALSE(hashtableIsRehashing(server.commands));

    sds xread = sdsnew("xread");
    void *entry = NULL;
    ASSERT_TRUE(hashtableFind(server.commands, xread, &entry));

    /* Mirror how the table routes a lookup: the low bits select the bucket and
     * the top byte of the hash is the tag compared within it. */
    uint64_t target = dictSdsCaseHash(xread);
    size_t mask = hashtableBuckets(server.commands) - 1;
    uint8_t target_tag = (uint8_t)(target >> 56);

    /* Find a 10-byte "xread\0...." whose hash collides with xread's bucket and
     * tag, so the lookup reaches the key comparison. */
    sds alias = sdsnewlen("xread\0\0\0\0\0", 10);
    int collided = 0;
    for (uint64_t i = 0; i < 50000000ULL && !collided; i++) {
        alias[6] = (char)i;
        alias[7] = (char)(i >> 8);
        alias[8] = (char)(i >> 16);
        alias[9] = (char)(i >> 24);
        uint64_t h = dictSdsCaseHash(alias);
        if ((h & mask) == (target & mask) && (uint8_t)(h >> 56) == target_tag) collided = 1;
    }
    ASSERT_TRUE(collided);

    /* The alias is not a known command; a length-aware compare must not let it
     * resolve to XREAD despite the hash collision. */
    void *aliased = NULL;
    bool found = hashtableFind(server.commands, alias, &aliased);
    EXPECT_FALSE(found);

    sdsfree(alias);
    sdsfree(xread);
}
