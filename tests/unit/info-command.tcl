start_server {tags {"info and its relative command"}} {
    test "Extract version and sha1 details from info command and print" {
        set i [r info]
        regexp {redis_version:(.*?)\r\n} $i - version
        regexp {redis_git_sha1:(.*?)\r\n} $i - sha1
        puts "Testing Valkey version $version ($sha1)"
    }

    test "info command with at most one sub command" {
        foreach arg {"" "all" "default" "everything"} {
            if {$arg == ""} {
                set info [r 0 info]
            } else {
                set info [r 0 info $arg]
            }

            assert { [string match "*redis_version*" $info] }
            assert { [string match "*used_cpu_user*" $info] }
            assert { ![string match "*sentinel_tilt*" $info] }
            assert { [string match "*used_memory*" $info] }
            if {$arg == "" || $arg == "default"} {
                assert { ![string match "*rejected_calls*" $info] }        
            } else {
                assert { [string match "*rejected_calls*" $info] }        
            }        
        }
    }

    test "info command with one sub-section" {
        set info [r info cpu]
        assert { [string match "*used_cpu_user*" $info] }
        assert { ![string match "*sentinel_tilt*" $info] }
        assert { ![string match "*used_memory*" $info] }

        set info [r info sentinel]
        assert { ![string match "*sentinel_tilt*" $info] }
        assert { ![string match "*used_memory*" $info] }

        set info [r info commandSTATS] ;# test case-insensitive compare
        assert { ![string match "*used_memory*" $info] }
        assert { [string match "*rejected_calls*" $info] }
    }

    test "info command with multiple sub-sections" {
        set info [r info cpu sentinel]
        assert { [string match "*used_cpu_user*" $info] }
        assert { ![string match "*sentinel_tilt*" $info] }
        assert { ![string match "*master_repl_offset*" $info] }

        set info [r info cpu all]
        assert { [string match "*used_cpu_user*" $info] }
        assert { ![string match "*sentinel_tilt*" $info] }
        assert { [string match "*used_memory*" $info] }
        assert { [string match "*master_repl_offset*" $info] }
        assert { [string match "*rejected_calls*" $info] }
        # check that we didn't get the same info twice
        assert { ![string match "*used_cpu_user_children*used_cpu_user_children*" $info] }

        set info [r info cpu default]
        assert { [string match "*used_cpu_user*" $info] }
        assert { ![string match "*sentinel_tilt*" $info] }
        assert { [string match "*used_memory*" $info] }
        assert { [string match "*master_repl_offset*" $info] }
        assert { ![string match "*rejected_calls*" $info] }
        # check that we didn't get the same info twice
        assert { ![string match "*used_cpu_user_children*used_cpu_user_children*" $info] }
    }

    test "info command includes used_active_time_main_thread field" {
        # Execute some commands to generate activity
        r set test_key test_value
        r get test_key
        r del test_key
        
        set info [r info]
        set active_time [getInfoProperty $info used_active_time_main_thread]
        
        # Verify the field has a non-zero value after activity
        assert {$active_time > 0}
    }

    test "info keystats reports the number of keys of each type" {
        r flushall
        # A different number of keys per type, all in the selected database.
        set expected {string 2 list 3 set 4 zset 5 hash 6 stream 7}
        foreach {type count} $expected {
            for {set j 0} {$j < $count} {incr j} {
                switch $type {
                    string {r set ${type}:$j v}
                    list {r rpush ${type}:$j v}
                    set {r sadd ${type}:$j v}
                    zset {r zadd ${type}:$j 1 v}
                    hash {r hset ${type}:$j f v}
                    stream {r xadd ${type}:$j * f v}
                }
            }
        }

        set info [r info keystats]
        assert_match "# Keystats\r\n*" $info
        foreach {type count} $expected {
            assert_equal $count [getInfoProperty $info ${type}_count] "${type}_count"
        }

        # A deleted key, and a key overwritten with another type, move the counts.
        r del hash:0
        r set list:0 v
        set info [r info keystats]
        assert_equal 5 [getInfoProperty $info hash_count]
        assert_equal 2 [getInfoProperty $info list_count]
        assert_equal 3 [getInfoProperty $info string_count]
    }

    test "info keystats is returned on request and by all, not by default" {
        assert_no_match "*# Keystats*" [r info]
        assert_no_match "*# Keystats*" [r info default]
        assert_match "*# Keystats*" [r info all]
        assert_match "*# Keystats*" [r info everything]
        assert_match "*# Keystats*" [r info server keystats]
    }

    test "info keystats counts the keys loaded from an RDB file" {
        r flushall
        r set string:0 v
        r rpush list:0 v
        r rpush list:1 v
        r debug reload
        set info [r info keystats]
        assert_equal 1 [getInfoProperty $info string_count]
        assert_equal 2 [getInfoProperty $info list_count]
        assert_equal 0 [getInfoProperty $info hash_count]
    } {} {needs:debug}

    test "info keystats sums the databases and follows SWAPDB and FLUSHDB" {
        r flushall
        r select 0
        r set string:0 v
        r rpush list:0 v
        r select 1
        r set string:1 v
        r hset hash:1 f v
        set info [r info keystats]
        assert_equal 2 [getInfoProperty $info string_count]
        assert_equal 1 [getInfoProperty $info list_count]
        assert_equal 1 [getInfoProperty $info hash_count]

        # The counts move with the keys: after the swap, database 1 holds what
        # was in database 0, and flushing it leaves the keys of the other one.
        r swapdb 0 1
        assert_equal $info [r info keystats]
        r flushdb
        set info [r info keystats]
        assert_equal 1 [getInfoProperty $info string_count]
        assert_equal 0 [getInfoProperty $info list_count]
        assert_equal 1 [getInfoProperty $info hash_count]

        r flushall
        set info [r info keystats]
        assert_equal 0 [getInfoProperty $info string_count]
        assert_equal 0 [getInfoProperty $info hash_count]
        r select 9
    } {OK} {singledb:skip cluster:skip}
   
}

start_cluster 3 0 {tags {logreqres:skip external:skip cluster}} {
    test "info keystats does not count the keys of a slot that is still being imported" {
        # {6ZJ} hashes to slot 16383, which node 2 owns, and {06S} to slot 0,
        # which node 0 owns.
        set importing_tag "{6ZJ}"
        set owned_tag "{06S}"
        assert_equal 16383 [R 2 cluster keyslot $importing_tag]
        assert_equal 0 [R 0 cluster keyslot $owned_tag]

        for {set j 0} {$j < 5} {incr j} {
            R 2 set ${importing_tag}:string:$j v
        }
        for {set j 0} {$j < 3} {incr j} {
            R 2 rpush ${importing_tag}:list:$j v
        }
        R 0 set ${owned_tag}:string v

        # Keep the source from pausing, so that the import stays in progress
        # once the target holds all the keys of the slot.
        foreach node {0 1 2} {
            R $node debug slotmigration prevent-pause 1
        }
        test_defer {
            foreach node {0 1 2} {
                R $node debug slotmigration prevent-pause 0
            }
        }

        assert_equal OK [R 2 cluster migrateslots slotsrange 16383 16383 node [R 0 cluster myid]]
        wait_for_condition 100 100 {
            [string match "*state waiting-to-pause*" [R 2 cluster getslotmigrations]]
        } else {
            fail "The export did not reach waiting-to-pause: [R 2 cluster getslotmigrations]"
        }
        wait_for_condition 100 100 {
            [R 0 cluster countkeysinslot 16383] == 8
        } else {
            fail "The target holds [R 0 cluster countkeysinslot 16383] of the 8 keys of slot 16383"
        }

        # The target holds the keys of the slot but does not own them yet: like
        # DBSIZE, the counts per type leave them out.
        assert_equal 1 [R 0 dbsize]
        set info [R 0 info keystats]
        assert_equal 1 [getInfoProperty $info string_count] "string_count of the target during the import"
        assert_equal 0 [getInfoProperty $info list_count] "list_count of the target during the import"

        # The source still owns them.
        set info [R 2 info keystats]
        assert_equal 5 [getInfoProperty $info string_count] "string_count of the source during the import"
        assert_equal 3 [getInfoProperty $info list_count] "list_count of the source during the import"

        # Once the import completes, the keys are the target's.
        foreach node {0 1 2} {
            R $node debug slotmigration prevent-pause 0
        }
        wait_for_condition 100 100 {
            [string match "*state success*" [R 0 cluster getslotmigrations]] &&
            [R 2 cluster countkeysinslot 16383] == 0
        } else {
            fail "The import did not complete: [R 0 cluster getslotmigrations], and the source holds [R 2 cluster countkeysinslot 16383] keys of slot 16383"
        }
        assert_equal 9 [R 0 dbsize]
        set info [R 0 info keystats]
        assert_equal 6 [getInfoProperty $info string_count] "string_count of the target after the import"
        assert_equal 3 [getInfoProperty $info list_count] "list_count of the target after the import"
        set info [R 2 info keystats]
        assert_equal 0 [getInfoProperty $info string_count] "string_count of the source after the import"
        assert_equal 0 [getInfoProperty $info list_count] "list_count of the source after the import"
    }

    test "info keystats does not count the keys of an import that is cancelled" {
        # {06S} hashes to slot 0, which node 0 owns. Node 1 holds no key.
        set tag "{06S}"
        assert_equal 0 [R 0 cluster keyslot $tag]
        assert_equal 0 [R 1 dbsize]
        R 0 set ${tag}:string v
        R 0 hset ${tag}:hash f v
        set slot_keys [R 0 cluster countkeysinslot 0]

        # Keep the source from pausing, so that the import stays in progress.
        foreach node {0 1 2} {
            R $node debug slotmigration prevent-pause 1
        }
        test_defer {
            foreach node {0 1 2} {
                R $node debug slotmigration prevent-pause 0
            }
        }

        assert_equal OK [R 0 cluster migrateslots slotsrange 0 0 node [R 1 cluster myid]]
        wait_for_condition 100 100 {
            [string match "*state waiting-to-pause*" [R 0 cluster getslotmigrations]]
        } else {
            fail "The export did not reach waiting-to-pause: [R 0 cluster getslotmigrations]"
        }
        wait_for_condition 100 100 {
            [R 1 cluster countkeysinslot 0] == $slot_keys
        } else {
            fail "The target holds [R 1 cluster countkeysinslot 0] of the $slot_keys keys of slot 0"
        }

        # While the import is in progress, a key of the slot changes type and
        # another one is deleted. The target applies them in this order, so it
        # has applied both once it holds one key less.
        R 0 set ${tag}:hash v
        R 0 del ${tag}:string
        wait_for_condition 100 100 {
            [R 1 cluster countkeysinslot 0] == $slot_keys - 1
        } else {
            fail "The target holds [R 1 cluster countkeysinslot 0] keys of slot 0, expected [expr {$slot_keys - 1}]"
        }

        assert_equal 0 [R 1 dbsize]
        set info [R 1 info keystats]
        assert_equal 0 [getInfoProperty $info string_count] "string_count of the target during the import"
        assert_equal 0 [getInfoProperty $info hash_count] "hash_count of the target during the import"
        set source_info [R 0 info keystats]

        # The target drops the keys of a cancelled import: they are never counted.
        assert_equal OK [R 0 cluster cancelslotmigrations]
        wait_for_condition 100 100 {
            [string match "*state failed*" [R 1 cluster getslotmigrations]] &&
            [R 1 cluster countkeysinslot 0] == 0
        } else {
            fail "The import was not cleaned up: [R 1 cluster getslotmigrations], and the target holds [R 1 cluster countkeysinslot 0] keys of slot 0"
        }
        set info [R 1 info keystats]
        assert_equal 0 [getInfoProperty $info string_count] "string_count of the target after the cancellation"
        assert_equal 0 [getInfoProperty $info hash_count] "hash_count of the target after the cancellation"
        assert_equal $source_info [R 0 info keystats]
    }
}
