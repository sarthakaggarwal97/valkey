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

/* A command name carrying extra bytes after an embedded NUL must not be looked
 * up as the real command it shares an ASCII prefix with. The command table
 * hashes the whole name but compares names with a C-string comparison that
 * stops at the first NUL, so a longer name whose hash lands on a real command's
 * bucket is wrongly accepted as that command (e.g. "xread\0...." as XREAD). */
TEST(CommandTable, LookupRejectsEmbeddedNulByteAlias) {
    /* Use a fixed hash seed so the crafted colliding name is reproducible. */
    uint8_t saved_seed[16];
    memcpy(saved_seed, hashtableGetHashFunctionSeed(), sizeof(saved_seed));
    uint8_t seed[16] = {0};
    hashtableSetHashFunctionSeed(seed);

    hashtable *commands = hashtableCreate(&commandSetType);

    struct serverCommand xread;
    memset(&xread, 0, sizeof(xread));
    xread.current_name = sdsnew("xread");
    EXPECT_TRUE(hashtableAdd(commands, &xread));

    /* A single entry occupies exactly one bucket, so every key hashes to it and
     * only the stored hash byte (the top byte of the hash) has to match for the
     * key comparison to run. */
    ASSERT_EQ(hashtableBuckets(commands), (size_t)1);
    uint64_t name_hash = hashtableGenCaseHashFunction("xread", 5);

    /* Build "xread\0" followed by four bytes until the alias's stored hash byte
     * equals the one for "xread". */
    char buf[10];
    memcpy(buf, "xread", 5);
    buf[5] = '\0';
    bool crafted = false;
    for (uint32_t i = 0; i < (1u << 24); i++) {
        buf[6] = (char)(i & 0xff);
        buf[7] = (char)((i >> 8) & 0xff);
        buf[8] = (char)((i >> 16) & 0xff);
        buf[9] = (char)((i >> 24) & 0xff);
        uint64_t h = hashtableGenCaseHashFunction(buf, sizeof(buf));
        if ((uint8_t)(h >> 56) == (uint8_t)(name_hash >> 56)) {
            crafted = true;
            break;
        }
    }
    ASSERT_TRUE(crafted);

    sds alias = sdsnewlen(buf, sizeof(buf));
    EXPECT_EQ(sdslen(alias), (size_t)10);

    /* The aliased name must not resolve to the real command. */
    void *entry = NULL;
    EXPECT_FALSE(hashtableFind(commands, alias, &entry));

    /* The real name still resolves, so the lookup path itself works. */
    sds real = sdsnew("xread");
    EXPECT_TRUE(hashtableFind(commands, real, &entry));

    sdsfree(alias);
    sdsfree(real);
    sdsfree(xread.current_name);
    hashtableRelease(commands);
    hashtableSetHashFunctionSeed(saved_seed);
}
