# Start a sentinel that monitors the server at primary_host:primary_port as
# primary_name. Returns a server dict that kill_server accepts. It also holds a
# client connected to the sentinel under "client", and the path of the
# sentinel's config file under "config_file".
#
# The sentinel only uses plaintext connections, which test servers accept on
# their plaintext port in TLS mode too.
proc start_sentinel {primary_name primary_host primary_port} {
    set dir [tmpdir server.sentinel]
    set config_file [file join $dir sentinel.conf]
    set stdout [file join $dir stdout]
    set stderr [file join $dir stderr]
    set port [find_available_port $::baseport $::portcount]

    set fd [open $config_file w]
    puts $fd "port $port"
    puts $fd "bind 127.0.0.1"
    puts $fd "dir $dir"
    puts $fd "sentinel monitor $primary_name $primary_host $primary_port 1"
    close $fd

    set pid [spawn_server $::VALKEY_SERVER_BIN $config_file $stdout $stderr {--sentinel}]
    set srv [dict create pid $pid stdout $stdout stderr $stderr config_file $config_file]

    wait_for_condition 1000 50 {
        [catch {valkey 127.0.0.1 $port 0 0} client] == 0
    } else {
        kill_server $srv
        fail "Sentinel did not start listening on port $port, see $stdout"
    }
    # The sentinel replies once it finished starting, which includes saving
    # its initial state to the config file.
    assert_equal PONG [$client ping]
    dict set srv client $client
    return $srv
}

# Return the current epoch that a sentinel saved in its config file.
proc sentinel_saved_current_epoch {config_file} {
    set fd [open $config_file]
    set config [read $fd]
    close $fd
    if {![regexp -line {^sentinel current-epoch (\S+)$} $config -> epoch]} {
        fail "No current-epoch in $config_file: $config"
    }
    return $epoch
}

start_server {tags {"sentinel external:skip"}} {
    test "Sentinel ignores a hello message with a negative epoch" {
        set primary_port [expr {$::tls ? [srv 0 pport] : [srv 0 port]}]
        set sentinel_srv [start_sentinel myprimary 127.0.0.1 $primary_port]
        test_defer [list kill_server $sentinel_srv]
        set sentinel [dict get $sentinel_srv client]
        set config_file [dict get $sentinel_srv config_file]

        wait_for_condition 300 100 {
            [lindex [r pubsub numsub __sentinel__:hello] 1] == 1
        } else {
            fail "Sentinel did not subscribe to the hello channel of the primary: [r pubsub numsub __sentinel__:hello]"
        }

        set current_epoch [sentinel_saved_current_epoch $config_file]
        set config_epoch [dict get [$sentinel sentinel primary myprimary] config-epoch]

        # A hello message is the ip, port and run ID of the sentinel that sends
        # it, its current epoch, and the name, ip, port and config epoch of the
        # primary. Sentinels format the epochs as unsigned, so a negative one is
        # invalid. Send one in each of the two epoch fields.
        set bad_port [find_available_port $::baseport $::portcount]
        set bad_runid [string repeat a 40]
        assert_equal 1 [r publish __sentinel__:hello \
            "127.0.0.1,$bad_port,$bad_runid,-1,myprimary,127.0.0.1,$primary_port,$config_epoch"]
        assert_equal 1 [r publish __sentinel__:hello \
            "127.0.0.1,$bad_port,$bad_runid,$current_epoch,myprimary,127.0.0.1,$primary_port,-1"]

        # The sentinel processes the messages of the channel in order. Once it
        # knows the sender of a valid hello message that was published last, it
        # is done with the two invalid ones.
        set good_port [find_available_port $::baseport $::portcount]
        set good_runid [string repeat b 40]
        assert_equal 1 [r publish __sentinel__:hello \
            "127.0.0.1,$good_port,$good_runid,$current_epoch,myprimary,127.0.0.1,$primary_port,$config_epoch"]
        wait_for_condition 300 100 {
            [string match "*$good_runid*" [$sentinel sentinel sentinels myprimary]]
        } else {
            fail "Sentinel did not process the hello messages, it knows: [$sentinel sentinel sentinels myprimary]"
        }

        assert_equal $current_epoch [sentinel_saved_current_epoch $config_file]
        assert_equal $config_epoch [dict get [$sentinel sentinel primary myprimary] config-epoch]
    }

    test "Sentinel refuses to start with an invalid epoch in its config file" {
        # The second one is below the smallest signed 64 bit number, which
        # strtoull() turns into a positive number. The last one is a quoted
        # value that holds a NUL byte after the first digit.
        foreach directive {
            "current-epoch -1"
            "current-epoch -9223372036854775809"
            "current-epoch 1x"
            "config-epoch myprimary -1"
            "leader-epoch myprimary -1"
            {current-epoch "1\x00x"}
        } {
            set config_file [tmpfile sentinel-invalid-epoch.conf]
            set fd [open $config_file w]
            # The address is taken by the primary, so a sentinel that accepts
            # the config file fails to start as well and does not block the test.
            puts $fd "port [srv 0 port]"
            puts $fd "bind 127.0.0.1"
            puts $fd "sentinel monitor myprimary 127.0.0.1 [srv 0 port] 1"
            puts $fd "sentinel $directive"
            close $fd

            catch {exec $::VALKEY_SERVER_BIN $config_file --sentinel} err
            # The error shows the line as the file has it. A backslash in the
            # pattern only matches one when it is escaped.
            set line [string map {\\ \\\\} "sentinel $directive"]
            assert_match "*FATAL CONFIG FILE ERROR*'$line'*Invalid epoch.*" $err
        }
    }

    test "Sentinel ignores a hello message with a NUL byte in an epoch" {
        set primary_port [expr {$::tls ? [srv 0 pport] : [srv 0 port]}]
        set sentinel_srv [start_sentinel myprimary 127.0.0.1 $primary_port]
        test_defer [list kill_server $sentinel_srv]
        set sentinel [dict get $sentinel_srv client]
        set config_file [dict get $sentinel_srv config_file]

        set current_epoch [sentinel_saved_current_epoch $config_file]
        set config_epoch [dict get [$sentinel sentinel primary myprimary] config-epoch]
        set next_epoch [expr {$current_epoch + 1}]
        set next_config_epoch [expr {$config_epoch + 1}]

        # Digits, a NUL byte and then something else are not a number. Send
        # such an epoch in each of the two epoch fields.
        #
        # A sentinel takes a hello message with its own PUBLISH as well, and
        # has processed the message when it replies.
        set nul [format %c 0]
        set peer_port [find_available_port $::baseport $::portcount]
        set peer_runid [string repeat c 40]
        assert_equal 1 [$sentinel publish __sentinel__:hello \
            "127.0.0.1,$peer_port,$peer_runid,${next_epoch}${nul}x,myprimary,127.0.0.1,$primary_port,$config_epoch"]
        assert_equal 1 [$sentinel publish __sentinel__:hello \
            "127.0.0.1,$peer_port,$peer_runid,$current_epoch,myprimary,127.0.0.1,$primary_port,${next_config_epoch}${nul}x"]

        assert_equal $current_epoch [sentinel_saved_current_epoch $config_file]
        assert_equal $config_epoch [dict get [$sentinel sentinel primary myprimary] config-epoch]

        # The same message with a valid epoch is taken.
        assert_equal 1 [$sentinel publish __sentinel__:hello \
            "127.0.0.1,$peer_port,$peer_runid,$next_epoch,myprimary,127.0.0.1,$primary_port,$config_epoch"]
        assert_equal $next_epoch [sentinel_saved_current_epoch $config_file]
    }
}
