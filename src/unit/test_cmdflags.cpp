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

TEST_F(CmdFlagsTest, EmbeddedNullDoesNotAliasCommandName) {
    /* The command table hashes the full sds length of a name but must not
     * treat a name with an embedded NUL byte as equal to its prefix, which a
     * plain strcasecmp comparison would, letting e.g. "xread\0group" alias
     * "xread". The comparator must distinguish names of different length. */
    char aliased[] = {'x', 'r', 'e', 'a', 'd', '\0', 'g', 'r', 'o', 'u', 'p'};
    sds name = sdsnew("xread");
    sds name_with_null = sdsnewlen(aliased, sizeof(aliased));

    EXPECT_FALSE(commandSetType.keyCompare(name, name_with_null));
    EXPECT_FALSE(originalCommandSetType.keyCompare(name, name_with_null));
    /* Identical names still compare equal. */
    EXPECT_TRUE(commandSetType.keyCompare(name, name));

    sdsfree(name);
    sdsfree(name_with_null);
}
