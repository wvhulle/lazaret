import re

ROOT_EICAR_COPY = "/root/invoice-copy.exe"
ROOT_DOCUMENT_COPY = "/root/payroll-copy.docm"
SAMPLE_DOCUMENTS = "/home/sample-user/Documents"
TRUSTED_FILES_LIST = "/var/lib/clamav/lazaret-local.sfp"
IGNORED_SIGNATURES_LIST = "/var/lib/clamav/lazaret-local.ign2"
FOREIGN_ALLOWLIST = "/var/lib/clamav/local.fp"
IGNORED_SIGNATURE = "Doc.Fixture.FalsePositive-1"
EICAR_SIGNATURE = "Win.Fixture.Agent-1"
SCAN_UNIT = "clamdscan.service"
SCANNED_FILE = "/var/lib/sample-scan/dropper.bin"
MERGED_CONFIG = "/run/lazaret/clamd.conf"
OVERRIDES_FILE = "/var/lib/lazaret/live-overrides.toml"
CLAMD_SOCKET = "/run/clamav/clamd.ctl"
PRIVILEGED_UNITS = (
    "lazaret-clamav-admin.service",
    "lazaret-settings-merge.service",
    "lazaret-reduction-expiry.service",
)
MAXIMUM_EXPOSURE = 3.0
REDUCTION_LIFETIME_SECONDS = 35
ADMIN_BUS_CALL = (
    "busctl --timeout=400 call page.codeberg.wvhulle.Lazaret.ClamavAdmin "
    "/page/codeberg/wvhulle/Lazaret/ClamavAdmin1 page.codeberg.wvhulle.Lazaret.ClamavAdmin1"
)
SESSION_CALL_DIRECTORY = "/tmp/vm-journey-session-calls"
SESSION_CALL_ANSWER = f"{SESSION_CALL_DIRECTORY}/answer"
SESSION_CALL_FINISHED = "session call finished"
SESSION_CALL_WAIT = timedelta(seconds=240)


def administrator_step(step_name):
    journey_step("administrator", step_name)


def set_value_arguments(setting_name, value_signature, value_text):
    return ["SetSettings", "a{sv}", "1", setting_name, value_signature, value_text]


def back_to_system_arguments(setting_name):
    return ["ResetSettings", "as", "1", setting_name]


def quoted_command(command_arguments):
    return " ".join(shlex.quote(command_argument) for command_argument in command_arguments)


def reset_start_limits():
    machine.succeed("systemctl reset-failed clamav-daemon.service lazaret-settings-merge.service")


def apply_as_root(method_arguments):
    reset_start_limits()
    return machine.execute(f"{ADMIN_BUS_CALL} {quoted_command(method_arguments)} 2>&1")


def assert_applied(call_outcome, expected_answer):
    call_status, call_output = call_outcome
    assert call_status == 0 and expected_answer in call_output, (
        f"expected the admin service to answer {expected_answer!r}:\n{call_output}"
    )


def start_apply_in_session(method_arguments):
    machine.succeed(f"install -d -o sample-user {SESSION_CALL_DIRECTORY}")
    machine.succeed(f"rm -f {SESSION_CALL_ANSWER}")
    session_script = (
        "#!/bin/sh\n"
        f"({ADMIN_BUS_CALL} {quoted_command(method_arguments)} 2>&1; echo '{SESSION_CALL_FINISHED}') "
        f"> {SESSION_CALL_ANSWER}\n"
    )
    write_root_file(f"{SESSION_CALL_DIRECTORY}/apply.sh", session_script)
    machine.succeed(f"chmod 755 {SESSION_CALL_DIRECTORY}/apply.sh")
    machine.succeed(as_sample_user(f"swaymsg exec {SESSION_CALL_DIRECTORY}/apply.sh"))


def session_call_answer():
    machine.wait_until_succeeds(
        f"grep -qF {shlex.quote(SESSION_CALL_FINISHED)} {SESSION_CALL_ANSWER}", timeout=SESSION_CALL_WAIT
    )
    return machine.succeed(f"cat {SESSION_CALL_ANSWER}")


def write_root_file(file_path, file_text):
    machine.succeed(f"printf '%s' {shlex.quote(file_text)} > {file_path}")


def permanent_override(setting_name, toml_value):
    return f'[{setting_name}]\nstate = "permanent"\nvalue = {toml_value}\n'


def merged_config():
    return machine.succeed(f"cat {MERGED_CONFIG}")


def stored_overrides():
    return machine.succeed(f"cat {OVERRIDES_FILE} || true")


def config_seen_by_clamd():
    clamd_process = machine.succeed("systemctl show --property=MainPID --value clamav-daemon.service").strip()
    return machine.succeed(f"nsenter --target {clamd_process} --mount cat /etc/clamav/clamd.conf")


def wait_for_clamd():
    wait_as_sample_user(f"clamdscan --config-file={MERGED_CONFIG} --ping 1", LONG_WAIT)


def wait_merged_line(merged_line):
    machine.wait_until_succeeds(f"grep -qF {shlex.quote(merged_line)} {MERGED_CONFIG}", timeout=LONG_WAIT)
    wait_for_clamd()


def merge_again():
    reset_start_limits()
    machine.succeed("systemctl restart lazaret-settings-merge.service")
    reset_start_limits()
    machine.succeed("systemctl start clamav-daemon.service")
    wait_for_clamd()


def scan_verdict_check(file_path, expected_verdict):
    found_check = f"{{ clamdscan --no-summary --fdpass {file_path} || true; }} | grep -q FOUND"
    return found_check if expected_verdict == "found" else f"! {found_check}"


def assert_scan_verdict(file_path, expected_verdict):
    machine.succeed(scan_verdict_check(file_path, expected_verdict))


def wait_scan_verdict(file_path, expected_verdict):
    machine.wait_until_succeeds(scan_verdict_check(file_path, expected_verdict), timeout=SHORT_WAIT)


def exposure_score(privileged_unit):
    exposure_report = machine.succeed(f"systemd-analyze security --no-pager {privileged_unit}")
    exposure_match = re.search(r"level for [^:]*:\s*([0-9.]+)", exposure_report.splitlines()[-1])
    assert exposure_match, f"no exposure score for {privileged_unit}:\n{exposure_report}"
    return float(exposure_match.group(1))


wait_lazaret_service()
machine.succeed("systemctl start clamav-daemon.service")
wait_for_clamd()
machine.succeed(f"cp {SAMPLES_DIRECTORY}/invoice.pdf.exe {ROOT_EICAR_COPY}")
machine.succeed(f"cp {SAMPLES_DIRECTORY}/payroll-macro.docm {ROOT_DOCUMENT_COPY}")
eicar_sha256 = sample_sha256("invoice.pdf.exe")
document_sha256 = sample_sha256("payroll-macro.docm")

with subtest("an allowlist entry for all users is listed with its warning, next to a foreign allowlist"):
    assert_scan_verdict(ROOT_DOCUMENT_COPY, "clean")
    administrator_step("check-allowlists-for-all-users")

with subtest("reporting an ignored detection again needs the password and shrinks the list"):
    administrator_step("report-ignored-detection-again")
    answer_password_prompt()
    machine.wait_until_succeeds(f"! grep -qF {IGNORED_SIGNATURE} {IGNORED_SIGNATURES_LIST}", timeout=SHORT_WAIT)
    wait_scan_verdict(ROOT_DOCUMENT_COPY, "found")
    machine.succeed(f"test -e {FOREIGN_ALLOWLIST}")

with subtest("cancelling or failing the password prompt trusts nothing"):
    administrator_step("quarantine-invoice-in-documents")
    wait_gone(f"{SAMPLE_DOCUMENTS}/invoice.pdf.exe")
    administrator_step("ask-to-trust-invoice-for-all-users")
    dismiss_password_prompt()
    machine.succeed(f"test ! -e {TRUSTED_FILES_LIST}")
    administrator_step("ask-to-trust-invoice-for-all-users")
    answer_password_prompt("not-the-password")
    dismiss_password_prompt()
    machine.succeed(f"test ! -e {TRUSTED_FILES_LIST}")
    assert_scan_verdict(ROOT_EICAR_COPY, "found")

with subtest("trusting a file for all users tells clamd and survives as a hash line"):
    administrator_step("ask-to-trust-invoice-for-all-users")
    answer_password_prompt()
    machine.wait_until_succeeds(
        f"grep -qxF {eicar_sha256}:68:Lazaret.TrustedFile {TRUSTED_FILES_LIST}", timeout=SHORT_WAIT
    )
    wait_scan_verdict(ROOT_EICAR_COPY, "clean")
    trusted_list_mode = machine.succeed(f"stat -c '%a %U' {TRUSTED_FILES_LIST}").strip()
    assert trusted_list_mode == "644 root", f"the trusted files list is {trusted_list_mode}"
    machine.succeed(f"journalctl --no-pager -o verbose -u lazaret-clamav-admin.service | grep -F {eicar_sha256} > /dev/null")
    administrator_step("check-invoice-trusted-for-all-users")

with subtest("removing the trust for all users reports the file again and drops the empty list"):
    administrator_step("stop-trusting-invoice-for-all-users")
    answer_password_prompt()
    machine.wait_until_succeeds(f"test ! -e {TRUSTED_FILES_LIST}", timeout=SHORT_WAIT)
    wait_scan_verdict(ROOT_EICAR_COPY, "found")

with subtest("a file trusted for me can be promoted to all users from Trusted Detections"):
    administrator_step("quarantine-payroll-in-documents")
    wait_gone(f"{SAMPLE_DOCUMENTS}/payroll-macro.docm")
    administrator_step("promote-payroll-trust-to-all-users")
    answer_password_prompt()
    machine.wait_until_succeeds(f"grep -q '^{document_sha256}:' {TRUSTED_FILES_LIST}", timeout=SHORT_WAIT)
    wait_scan_verdict(ROOT_DOCUMENT_COPY, "clean")

with subtest("Run Now on the Manual Scan page runs the system scan without a password"):
    machine.succeed(f"cp {SAMPLES_DIRECTORY}/invoice.pdf.exe {SCANNED_FILE}")
    administrator_step("run-system-scan-now")
    machine.wait_until_succeeds(
        f"journalctl --no-pager -o cat -u {SCAN_UNIT} | grep -F {SCANNED_FILE} | grep 'FOUND$' > /dev/null", timeout=LONG_WAIT
    )
    machine.wait_until_succeeds(f"systemctl show -p Result --value {SCAN_UNIT} | grep -qx exit-code", timeout=SHORT_WAIT)
    scan_exit_status = machine.succeed(f"systemctl show -p ExecMainStatus --value {SCAN_UNIT}").strip()
    assert scan_exit_status == "1", f"a detection should exit 1: {scan_exit_status}"

with subtest("finding malware is not shown as a scanner failure"):
    administrator_step("check-found-malware-is-not-a-failure")

with subtest("the scan's journal line becomes a detection that is not called blocked"):
    wait_notification(EICAR_SIGNATURE)
    administrator_step("check-scan-detection-alert")

with subtest("the Lazaret schedule is locked because the system has a timer"):
    administrator_step("check-schedule-locked-by-system-timer")

with subtest("signature sources have their own page"):
    administrator_step("check-signature-sources-page")

with subtest("the privileged units run sandboxed"):
    for privileged_unit in PRIVILEGED_UNITS:
        unit_exposure = exposure_score(privileged_unit)
        assert unit_exposure <= MAXIMUM_EXPOSURE, f"{privileged_unit} exposure {unit_exposure}"

with subtest("the socket survives a daemon restart"):
    machine.succeed(f"test -e {CLAMD_SOCKET}")
    machine.succeed("systemctl restart clamav-daemon.service")
    machine.succeed(f"test -e {CLAMD_SOCKET}")
    wait_for_clamd()

with subtest("live tuning is on by default and the daemon sees the merged configuration"):
    machine.succeed("grep -qx DetectPUA /etc/lazaret/tunable-settings")
    daemon_unit = machine.succeed("systemctl cat clamav-daemon.service")
    assert f"BindReadOnlyPaths=-{MERGED_CONFIG}:/etc/clamav/clamd.conf" in daemon_unit, (
        "clamd does not see the merged configuration"
    )
    assert "--config-file" not in daemon_unit, "clamd is started with --config-file"
    assert "DatabaseDirectory" in merged_config(), "the merged configuration is incomplete"
    assert config_seen_by_clamd() == merged_config(), "clamd sees another configuration"

with subtest("a user change asks for a password, shows the change, and applies"):
    start_apply_in_session(set_value_arguments("MaxThreads", "x", "7"))
    answer_password_prompt()
    first_answer = session_call_answer()
    assert "applied" in first_answer, first_answer
    assert "MaxThreads 7" in merged_config(), "the change did not reach the merged configuration"
    wait_for_clamd()

with subtest("authorization is not retained, so a second change asks again"):
    start_apply_in_session(set_value_arguments("MaxThreads", "x", "9"))
    dismiss_password_prompt()
    second_answer = session_call_answer()
    assert "applied" not in second_answer, f"applied without a new password: {second_answer}"
    assert "MaxThreads 9" not in merged_config(), "a refused change reached clamd"

with subtest("each Scanner Engine setting shows where its value comes from"):
    wait_lazaret_service()
    administrator_step("check-engine-settings-sources")

with subtest("a setting the system doesn't allow offers only its configuration line"):
    administrator_step("copy-disallowed-setting-line")

with subtest("editing and confirming applies through a real password prompt"):
    administrator_step("confirm-max-threads-change")
    answer_password_prompt()
    wait_merged_line("MaxThreads 8")

with subtest("a second change starts from the value just applied"):
    administrator_step("cancel-second-max-threads-change")

with subtest("the changed row shows its runtime change and reverts it in place"):
    administrator_step("revert-max-threads-in-row")
    answer_password_prompt()
    wait_merged_line("MaxThreads 4")
    administrator_step("check-max-threads-from-system")

with subtest("protected and unlisted settings are refused by the admin service"):
    for setting_name, value_text in (
        ("VirusEvent", "/bin/sh"),
        ("User", "root"),
        ("MaxFileSize", "1M"),
        ("MaxThreads", "many"),
    ):
        refused_status, refused_output = apply_as_root(set_value_arguments(setting_name, "s", value_text))
        assert refused_status != 0, f"{setting_name} was accepted: {refused_output}"
    refused_merge = merged_config()
    assert all(
        refused_text not in refused_merge for refused_text in ("VirusEvent", "User root", "MaxFileSize")
    ), refused_merge

with subtest("a protected key planted in the stored changes makes the merge fall back to the base"):
    write_root_file(
        OVERRIDES_FILE,
        permanent_override("VirusEvent", '"/bin/sh"') + "\n" + permanent_override("MaxThreads", "5"),
    )
    merge_again()
    fallback_merge = merged_config()
    assert "VirusEvent" not in fallback_merge and "MaxThreads 5" not in fallback_merge, fallback_merge
    assert "MaxThreads 4" in fallback_merge, fallback_merge

with subtest("clamd still starts when the stored changes cannot be read"):
    machine.succeed(f"printf 'not toml at all\\n\\0\\0' > {OVERRIDES_FILE}")
    merge_again()

with subtest("a restart that fails restores the previous settings"):
    write_root_file(OVERRIDES_FILE, permanent_override("MaxThreads", "6"))
    merge_again()
    assert_applied(apply_as_root(set_value_arguments("MaxThreads", "x", "3")), "rolled-back")
    assert "value = 6" in stored_overrides(), "the stored changes were not restored"
    assert "MaxThreads 3" not in merged_config(), "the failed value stayed in the merged configuration"
    wait_for_clamd()

with subtest("a change that reduces protection ends on its own"):
    assert_applied(apply_as_root(set_value_arguments("DetectPUA", "b", "false")), "applied")
    reduced_overrides = stored_overrides()
    assert "temporary-reduction" in reduced_overrides, reduced_overrides
    assert "DetectPUA no" in config_seen_by_clamd(), "clamd did not get the reduction"
    time.sleep(REDUCTION_LIFETIME_SECONDS)
    machine.succeed("systemctl start lazaret-reduction-expiry.service")
    wait_for_clamd()
    assert "DetectPUA no" not in config_seen_by_clamd(), "the reduction did not end"
    machine.succeed("journalctl --no-pager -o verbose LAZARET_ACTION=expire-reductions | grep -F DetectPUA > /dev/null")

with subtest("going back to the system configuration removes the change"):
    assert_applied(apply_as_root(back_to_system_arguments("MaxThreads")), "applied")
    wait_for_clamd()
    assert "MaxThreads 4" in config_seen_by_clamd(), "clamd kept the change"

with subtest("a rebuild that changes the base reaches clamd without a reboot"):
    machine.succeed("/run/current-system/specialisation/newBase/bin/switch-to-configuration test")
    wait_merged_line("MaxThreads 11")
    assert "MaxThreads 11" in config_seen_by_clamd(), "clamd did not get the new base"

copy_journey_artifacts()
