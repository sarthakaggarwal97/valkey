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

TEST_F(CmdFlagsTest, CommandLookupRejectsEmbeddedNul) {
    /* The command set is hashed over the whole sds but compared with a
     * NUL-terminated string compare, so a name that equals a real command only
     * up to an embedded NUL byte can resolve to that command when its trailing
     * bytes happen to hash onto the command's bucket and tag. A name with such
     * an embedded NUL must never resolve to the command spelled by its prefix,
     * whatever its trailing bytes hash to. */
    sds name = sdsnew("get");
    void *entry = NULL;
    ASSERT_TRUE(hashtableFind(server.commands, name, &entry));
    sdsfree(name);

    /* "get" (3 bytes) + NUL + four varying bytes: strcasecmp sees only "get",
     * so a hit means the embedded-NUL name aliased the GET command. One name in
     * about 2^14 collides, so this range of suffixes contains a hit with
     * certainty on the unfixed code. */
    int aliased = 0;
    sds probe = sdsnewlen("get\0\0\0\0\0", 8);
    for (uint32_t suffix = 0; suffix < (1u << 20); suffix++) {
        memcpy(probe + 4, &suffix, 4);
        void *found = NULL;
        if (hashtableFind(server.commands, probe, &found)) {
            aliased = 1;
            break;
        }
    }
    sdsfree(probe);
    EXPECT_EQ(aliased, 0);
}

TEST_F(CmdFlagsTest, CommandLookupIsCaseInsensitive) {
    sds lower = sdsnew("get");
    sds mixed = sdsnew("GeT");
    void *expected = NULL;
    void *found = NULL;

    /* EXPECT (not ASSERT) so cleanup below still runs on failure */
    EXPECT_TRUE(hashtableFind(server.commands, lower, &expected));
    EXPECT_TRUE(hashtableFind(server.commands, mixed, &found));
    EXPECT_EQ(found, expected);

    found = NULL;
    EXPECT_TRUE(hashtableFind(server.orig_commands, mixed, &found));
    EXPECT_EQ(found, expected);

    sdsfree(lower);
    sdsfree(mixed);
}
