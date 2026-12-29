# Test-First Evidence (Constitution IV)

Output from before each implementation. Functions existed as empty stubs, so failures show missing behaviour.

## Setup (T001, T003)

```text
test ci_runs_every_check_for_main ... FAILED    (ci.yml: No such file or directory)
test ci_uses_the_declared_rust_version ... FAILED    (ci.yml: No such file or directory)
test ci_runs_every_check_for_main ... ok
test ci_uses_the_declared_rust_version ... ok
test pseudo_terminals_are_for_tests_only ... FAILED
test runtime_dependencies_are_the_justified_ones ... FAILED
assertion failed: has_unix("dev-dependencies")
assertion `left == right` failed
  left: []
test result: FAILED. 2 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
error: test failed, to rerun pass `--test project`
```

## Foundational (T006-T010)

```text
test config::tests::command_line_wins_over_file_and_file_over_defaults ... FAILED
test config::tests::netmask_limits ... FAILED
test config::tests::defaults_suit_the_box ... FAILED
test config::tests::wrong_sizes ... FAILED
test transport::serial::tests::bytes_pass_unchanged ... FAILED
test config::tests::sizes ... FAILED
test transport::serial::tests::specs ... FAILED
test transport::serial::tests::errors_name_the_port_and_the_remedy ... FAILED
test config::tests::wrong_files_are_errors ... FAILED
test transport::serial::tests::silence_ends_with_the_timeout ... FAILED
test transport::telnet::tests::closed_connection_is_an_error ... FAILED
test transport::telnet::tests::data_byte_ff_split_between_reads ... FAILED
test transport::telnet::tests::data_byte_ff_is_doubled_on_the_wire ... FAILED
test transport::telnet::tests::endpoints ... FAILED
test transport::telnet::tests::nobody_listens ... FAILED
test transport::telnet::tests::discarding_input ... FAILED
test transport::telnet::tests::options_are_refused_and_removed ... FAILED
test transport::telnet::tests::silence_ends_with_the_timeout ... FAILED
test transport::serial::tests::discarding_input ... FAILED
test result: FAILED. 0 passed; 19 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.03s
test settings_file_is_checked_before_connecting ... FAILED
test failures_have_status_1_and_go_to_stderr ... FAILED
test help_shows_options_with_defaults ... FAILED
test wrong_usage_has_status_2 ... FAILED
test result: FAILED. 0 passed; 4 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s
test ci_runs_every_check_for_main ... ok
test ci_uses_the_declared_rust_version ... ok
test fixtures_do_not_identify_a_box ... FAILED
test pseudo_terminals_are_for_tests_only ... ok
test runtime_dependencies_are_the_justified_ones ... ok
test result: FAILED. 4 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

      1 tests/fixtures/hi3798mv100_boot.log: No such file or directory (os error 2)
      3   left: Some(0)
     19 not yet implemented
      2  right: Some(1)
      1  right: Some(2)
      1 "--serial " is missing:
```

## Story 1 (T017-T020)

```text
test console::tests::commands_in_a_row ... FAILED
test console::tests::additional_prompts ... FAILED
test console::tests::console_that_is_already_ready ... FAILED
test console::tests::garbled_echo ... FAILED
test console::tests::ctrl_c_is_always_waiting ... FAILED
test console::tests::draining_ends_after_3_seconds ... FAILED
test console::tests::extra_prompts_do_not_reach_the_next_command ... FAILED
test console::tests::stuck_command_is_stopped ... FAILED
test console::tests::prompt_after_the_recorded_startup ... FAILED
test console::tests::lookalikes_are_not_prompts ... FAILED
test console::tests::reply_has_neither_echo_nor_prompt ... FAILED
test console::tests::unknown_command ... FAILED
test console::tests::waiting_ends_with_the_limit ... FAILED
test tests::only_input_from_before_the_power_cycle_is_dropped ... FAILED
test console::tests::prompt_variants ... FAILED
test result: FAILED. 19 passed; 15 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.06s
test printenv_after_the_user_switches_the_power ... FAILED
test printenv_after_reset_command ... FAILED
test printenv_with_an_extra_prompt ... FAILED
test printenv_without_power_cycle ... FAILED
test power_cycle_problems ... FAILED
test result: FAILED. 4 passed; 5 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s
test readme_covers_every_option_and_action ... FAILED
test result: FAILED. 5 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.00s

      3 assertion `left == right` failed: Error: This action isn't available yet.
      1 Error: This action isn't available yet.
     15 not yet implemented
      1 This action isn't available yet.
```

## Story 2 (T027, T028)

```text
test console::tests::console_that_is_not_ready_has_advice ... FAILED
test console::tests::nothing_received ... FAILED
test console::tests::running_operating_system_is_recognised ... FAILED
test console::tests::unknown_prompt_shows_the_last_lines ... FAILED
test console::tests::starting_kernel_ends_the_attempt_at_once ... FAILED
test result: FAILED. 34 passed; 5 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.06s
test running_android_is_explained ... FAILED
test unknown_prompt_is_explained ... FAILED
test started_system_is_explained ... FAILED
test silent_box_is_explained ... FAILED
test result: FAILED. 9 passed; 4 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.05s

      1 root@Hi3798MV100:/ # : The U-Boot prompt did not appear in 60 seconds.
      4 The U-Boot prompt did not appear in 1 seconds.
      1 The U-Boot prompt did not appear in 5 seconds.
      1 the u-boot prompt did not appear in 60 seconds.
      2 The U-Boot prompt did not appear in 60 seconds.
```

## Makefile (T059)

```text
test make_passes_other_options ... FAILED
test make_uses_the_serial_port_and_reports_failures ... FAILED
test make_runs_printenv ... FAILED
test make_has_a_target_for_every_action ... FAILED
test result: FAILED. 13 passed; 4 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.08s

      2 assertion `left == right` failed: make: *** No rule to make target 'printenv'.  Stop.
      1 assertion `left == right` failed: make: *** No targets specified and no makefile found.  Stop.
```

## Makefile as root (found on the first hardware attempt)

```text
test make_explains_missing_cargo ... FAILED
test make_can_run_only_the_program_as_root ... FAILED
test result: FAILED. 4 passed; 2 failed; 0 ignored; 0 measured; 13 filtered out; finished in 0.38s
```

`SUDO` as a switch:

```text
test make_explains_missing_cargo ... FAILED
test make_switches_turn_on_and_off ... FAILED
test result: FAILED. 4 passed; 2 failed; 0 ignored; 0 measured; 13 filtered out; finished in 0.39s
```

## Lost character (found on the real box)

```text
test console::tests::garbled_command_is_never_run ... FAILED
test console::tests::garbled_command_is_typed_again ... FAILED
test result: FAILED. 38 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.06s
test printenv_when_a_character_gets_lost ... FAILED
test result: FAILED. 19 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.09s
```

## Login prompt (the box starts Linux from its eMMC)

```text
test console::tests::running_operating_system_is_recognised ... FAILED
test result: FAILED. 19 passed; 1 failed; 0 ignored; 0 measured; 20 filtered out; finished in 0.01s
```

## Ping (T034 and T037, the parts for `ping`)

```text
test console::tests::ping_answers ... FAILED
test console::tests::setenv_escapes_and_checks_values ... FAILED
test result: FAILED. 40 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.06s
test make_runs_ping ... FAILED
test ping_sets_up_the_network_and_reports_the_answer ... FAILED
test result: FAILED. 20 passed; 2 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.78s
```

## Transfers (T032 to T037)

```text
test console::tests::failed_transfer_ends_at_once ... FAILED
test console::tests::progress_extends_the_limit_of_a_transfer ... FAILED
test console::tests::transfers ... FAILED
test device::tests::chips ... FAILED
test device::tests::reads ... FAILED
test device::tests::safe_writes ... FAILED
test device::tests::unsafe_writes ... FAILED
test tftp::tests::a_new_request_starts_over ... FAILED
test tftp::tests::clients_without_options ... FAILED
test tftp::tests::download_with_the_options_of_the_box ... FAILED
test tftp::tests::nonsense_is_ignored ... FAILED
test tftp::tests::option_reply_is_never_repeated_by_itself ... FAILED
test tftp::tests::other_computers_are_ignored ... FAILED
test tftp::tests::stops_at_once_and_frees_the_port ... FAILED
test tftp::tests::only_a_timeout_makes_it_send_again ... FAILED
test tftp::tests::start_failures_are_explained ... FAILED
test tftp::tests::too_much_data_is_refused ... FAILED
test tftp::tests::unexpected_requests_are_refused ... FAILED
test tftp::tests::upload_with_the_options_of_the_box ... FAILED
test tftp::tests::block_numbers_start_over_after_65535 ... FAILED
test result: FAILED. 42 passed; 20 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.06s
test make_passes_the_options_of_transfers ... FAILED
test serial_flash_is_refused ... FAILED
test unsafe_transfers_are_refused_before_connecting ... FAILED
test result: FAILED. 22 passed; 3 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.73s
tests/transfer.rs: error: unrecognized subcommand 'upload'
```

## Boot (T044 to T048)

```text
test actions::tests::kernel_arguments ... FAILED
test actions::tests::images_that_do_not_fit ... FAILED
test actions::tests::images_go_to_a_chosen_address ... FAILED
test actions::tests::images_go_to_the_top_of_linux_memory ... FAILED
test console::tests::refused_kernel ... FAILED
test console::tests::loady_that_does_not_begin ... FAILED
test console::tests::start_without_waiting ... FAILED
test console::tests::started_kernel ... FAILED
test ymodem::tests::a_late_answer_does_not_count_for_the_next_block ... FAILED
test ymodem::tests::blocks_are_repeated_on_request_and_after_silence ... FAILED
test ymodem::tests::checksum_when_the_receiver_wants_it ... FAILED
test ymodem::tests::crc_is_the_one_of_xmodem ... FAILED
test ymodem::tests::end_may_be_acknowledged_once_without_a_closing_header ... FAILED
test ymodem::tests::progress_counts_accepted_bytes ... FAILED
test ymodem::tests::receiver_can_cancel ... FAILED
test ymodem::tests::silence_ends_after_a_minute ... FAILED
test ymodem::tests::start_signal_after_the_header_is_ignored ... FAILED
test ymodem::tests::whole_file_with_crc ... FAILED
test ymodem::tests::block_numbers_wrap ... FAILED
test result: FAILED. 62 passed; 19 failed; 0 ignored; 0 measured; 0 filtered out; finished in 3.09s
test boot_options_are_checked ... FAILED
test boot_over_the_serial_line_shows_the_kernel ... FAILED
test unsafe_boots_are_refused_before_connecting ... FAILED
test result: FAILED. 25 passed; 3 failed; 0 ignored; 0 measured; 0 filtered out; finished in 1.73s
tests/transfer.rs: error: unrecognized subcommand 'boot'
```

`only_harmless_commands_are_sent` (T049) with `saveenv` added to the program for a moment:

```text
test only_harmless_commands_are_sent ... FAILED
saveenv
test result: FAILED. 0 passed; 1 failed; 0 ignored; 0 measured; 10 filtered out; finished in 2.15s
```

## Cancelled serial upload (T057)

Comparing the messages with the contract showed that this one didn't say what to check.

```text
thread 'ymodem::tests::receiver_can_cancel' panicked at src/ymodem.rs:
The box cancelled the transfer.
```

## Python commands (T055)

`commands_of_the_python_version_are_accepted` passed at once, because the options existed. It failed with `--addr`
renamed for a moment, so it does notice changes.
