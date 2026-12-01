# Tests that run a Sentinel next to a server started by this test suite.
# The Sentinel suite itself is under tests/sentinel.

# Return the current epoch of a Sentinel, as it persists it in its config file.
proc sentinel_current_epoch {sentinel config_file} {
    assert_equal OK [$sentinel sentinel flushconfig]
    set config [read_file $config_file]
    if {![regexp -line {^sentinel current-epoch (\d+)$} $config _ epoch]} {
        fail "No current-epoch in $config_file: $config"
    }
    return $epoch
}

start_server {tags {"sentinel external:skip"}} {
    test "Sentinel does not adopt a negative epoch from a hello message" {
        set host [srv 0 host]
        # The Sentinel has no TLS configuration, so it monitors the plaintext port.
        set primary_port [expr {$::tls ? [srv 0 pport] : [srv 0 port]}]

        set sentinel_port [find_available_port $::baseport $::portcount]
        set dir [tmpdir server.sentinel]
        set config_file [file join $dir sentinel.conf]
        set stdout [file join $dir stdout]
        set stderr [file join $dir stderr]
        write_file $config_file [join [list \
            "bind $host" \
            "port $sentinel_port" \
            "sentinel monitor mymaster $host $primary_port 2"] "\n"]

        set pid [spawn_server $::VALKEY_SERVER_BIN $config_file $stdout $stderr {--sentinel}]
        test_defer [list kill_server [dict create pid $pid stdout $stdout stderr $stderr]]
        wait_for_condition 500 100 {
            [count_message_lines $stdout "Sentinel ID is"] > 0
        } else {
            fail "Sentinel did not start: [read_file $stdout] [read_file $stderr]"
        }
        set sentinel [valkey $host $sentinel_port 0 0]
        test_defer [list $sentinel close]

        set epoch [sentinel_current_epoch $sentinel $config_file]

        # A hello as another Sentinel sends it straight to this one, except
        # that it announces -1 as its current epoch.
        set peer_port [find_available_port $::baseport $::portcount]
        set peer_id 0123456789abcdef0123456789abcdef01234567
        $sentinel publish __sentinel__:hello \
            "$host,$peer_port,$peer_id,-1,mymaster,$host,$primary_port,0"

        assert_equal [sentinel_current_epoch $sentinel $config_file] $epoch \
            "current-epoch after a hello with epoch -1"
    }

    test "Sentinel refuses to start with an invalid epoch in its config file" {
        set host [srv 0 host]
        set primary_port [expr {$::tls ? [srv 0 pport] : [srv 0 port]}]
        set sentinel_port [find_available_port $::baseport $::portcount]
        set config_file [file join [tmpdir server.sentinel] sentinel.conf]

        foreach {option epoch} {
            "current-epoch" -1
            "current-epoch" 1a
            "config-epoch mymaster" -1
            "leader-epoch mymaster" -1
        } {
            write_file $config_file [join [list \
                "bind $host" \
                "port $sentinel_port" \
                "sentinel monitor mymaster $host $primary_port 2" \
                "sentinel $option $epoch"] "\n"]

            # The Sentinel exits while it loads its config file.
            catch {exec $::VALKEY_SERVER_BIN $config_file --sentinel} err
            assert_match "*Invalid epoch in [lindex $option 0] option.*" $err
        }
    }
}
