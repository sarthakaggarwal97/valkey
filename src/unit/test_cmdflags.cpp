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

/* A name whose bytes before an embedded NUL byte equal a command's name must
 * not be looked up as that command. The command set hashes the whole sds but
 * compared keys with strcasecmp(), which stops at the first NUL, so a name like
 * "xread\0...." could resolve to "xread" whenever its hash landed in the same
 * bucket. A client has no reason to send such a name; the lookup must treat it
 * as a different, unknown command. */
TEST_F(CmdFlagsTest, CommandLookupRejectsEmbeddedNul) {
    /* A one-entry command set keeps every lookup in a single bucket, so only
     * the stored entry's high hash bits decide whether a key reaches the key
     * comparison. That lets us build an aliasing name deterministically,
     * independent of the random hash seed and of the comparison itself. */
    hashtable *commands = hashtableCreate(&commandSetType);
    struct serverCommand cmd;
    memset(&cmd, 0, sizeof(cmd));
    cmd.fullname = sdsnew("xread");
    cmd.current_name = cmd.fullname;
    hashtableAdd(commands, &cmd);

    /* highBits() in hashtable.c stores the top 8 bits of the hash. */
    uint8_t target_h2 = (uint8_t)(dictSdsCaseHash(cmd.current_name) >> 56);

    /* "xread" + NUL + four varying bytes. strcasecmp() stops at the NUL, so
     * each such name compares equal to "xread"; we only need matching high hash
     * bits so the single-bucket lookup reaches that comparison. */
    char buf[10];
    memcpy(buf, "xread", 5);
    buf[5] = '\0';
    sds alias = NULL;
    const int max_attempts = 1 << 20;
    for (int i = 0; i < max_attempts; i++) {
        buf[6] = (char)(i & 0xff);
        buf[7] = (char)((i >> 8) & 0xff);
        buf[8] = (char)((i >> 16) & 0xff);
        buf[9] = (char)((i >> 24) & 0xff);
        sds candidate = sdsnewlen(buf, sizeof(buf));
        if ((uint8_t)(dictSdsCaseHash(candidate) >> 56) == target_h2) {
            alias = candidate;
            break;
        }
        sdsfree(candidate);
    }
    ASSERT_TRUE(alias != NULL) << "no hash-colliding alias found in " << max_attempts << " attempts";
    EXPECT_EQ(sdslen(alias), (size_t)10);

    /* The 10-byte name must not resolve to the 5-byte "xread", even though its
     * bytes before the NUL and its high hash bits both match. */
    bool found = hashtableFind(commands, alias, NULL);
    EXPECT_FALSE(found) << "name with an embedded NUL was looked up as its NUL-truncated prefix";

    sdsfree(alias);
    sdsfree(cmd.fullname);
    hashtableRelease(commands);
}
