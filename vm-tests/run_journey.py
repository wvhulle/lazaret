import shlex
import time
from datetime import timedelta

JOURNEY_ENVIRONMENT = (
    "XDG_RUNTIME_DIR=/run/user/1000 "
    "DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/1000/bus "
    "SWAYSOCK=/tmp/sway-ipc.sock "
    "WAYLAND_DISPLAY=wayland-1 "
    "YDOTOOL_SOCKET=/run/ydotoold/socket "
    "PATH=/run/wrappers/bin:/run/current-system/sw/bin"
)
ARTIFACTS_DIRECTORY = "/tmp/vm-journey-artifacts"
SAMPLES_DIRECTORY = "/etc/lazaret-test/samples"
SAMPLE_PASSWORD = "sample-password"
APPLICATION_BUS_NAME = "page.codeberg.wvhulle.Lazaret"
PASSWORD_PROMPT_TITLE = "Authenticat"
REQUEST_LOG_ADDRESS = "http://internet:8080/requests"
SHORT_WAIT = timedelta(seconds=60)
LONG_WAIT = timedelta(seconds=120)
STEP_TIMEOUT = timedelta(minutes=10)
FOLLOW_UP_PROMPT_WAIT = timedelta(seconds=10)
PROMPT_SETTLE_SECONDS = 1
ENTER_KEY = "28:1 28:0"
ESCAPE_KEY = "1:1 1:0"


def as_sample_user(script):
    return f"runuser -u sample-user -- env {JOURNEY_ENVIRONMENT} sh -c {shlex.quote(script)}"


def wait_for_desktop_session():
    machine.wait_for_unit("multi-user.target")
    machine.wait_until_succeeds(as_sample_user("swaymsg -t get_outputs"), timeout=timedelta(seconds=120))
    machine.wait_until_succeeds(
        as_sample_user("systemctl --user is-active graphical-session.target"), timeout=SHORT_WAIT
    )
    machine.succeed(f"install -d -o sample-user {ARTIFACTS_DIRECTORY}")


def copy_journey_artifacts():
    machine.copy_from_machine(ARTIFACTS_DIRECTORY, "artifacts")


def journey_step(journey_name, step_name):
    step_status, step_output = machine.execute(
        as_sample_user(f"xtask vm-journey {journey_name} {step_name} 2>&1"), timeout=STEP_TIMEOUT
    )
    print(step_output)
    if step_status != 0:
        copy_journey_artifacts()
        raise AssertionError(f"the step {step_name} failed:\n{step_output}")


def wait_as_sample_user(script, timeout=SHORT_WAIT):
    machine.wait_until_succeeds(as_sample_user(script), timeout=timeout)


def holds_as_sample_user_within(script, timeout):
    try:
        wait_as_sample_user(script, timeout)
    except Exception:
        return False
    return True


def shell_path(file_path):
    return f'"$(printf {shlex.quote(file_path)})"'


def wait_gone(file_path, timeout=SHORT_WAIT):
    wait_as_sample_user(f"test ! -e {shell_path(file_path)}", timeout)


def wait_blocked(file_path):
    wait_as_sample_user(
        f"cat {shlex.quote(file_path)} 2>&1 >/dev/null | grep -qE 'Operation not permitted|Permission denied'"
    )


def notification_listing_check(jq_filter):
    return f"makoctl list -j | jq -e {shlex.quote(jq_filter)}"


def wait_notification(mentioned_text):
    wait_as_sample_user(
        notification_listing_check(f"[.. | strings | select(contains({json_string(mentioned_text)}))] | length > 0")
    )


def wait_notification_withdrawn(mentioned_text):
    wait_as_sample_user(
        notification_listing_check(f"[.. | strings | select(contains({json_string(mentioned_text)}))] | length == 0")
    )


def wait_any_notification():
    wait_as_sample_user(notification_listing_check('[.. | objects | select(has("summary"))] | length > 0'))


def dismiss_notifications():
    machine.succeed(as_sample_user("makoctl dismiss --all"))


def invoke_latest_notification():
    machine.succeed(as_sample_user("makoctl invoke"))


def json_string(plain_text):
    return '"' + plain_text.replace("\\", "\\\\").replace('"', '\\"') + '"'


def wait_tray_status(tray_status):
    wait_as_sample_user(
        "busctl --user get-property "
        "$(busctl --user list --no-legend | awk '/StatusNotifierItem/ {print $1; exit}') "
        f"/StatusNotifierItem org.kde.StatusNotifierItem Status | grep -qx 's \"{tray_status}\"'"
    )


def wait_lazaret_service():
    wait_as_sample_user("systemctl --user is-active lazaret.service")
    wait_as_sample_user(f"busctl --user list --no-legend | grep -q '^{APPLICATION_BUS_NAME} '")
    wait_as_sample_user("busctl --user list --no-legend | grep -q StatusNotifierItem")


def sway_tree_check(jq_filter):
    return f"swaymsg -t get_tree | jq -e {shlex.quote(jq_filter)}"


def wait_lazaret_window():
    wait_as_sample_user(
        sway_tree_check(f'[.. | objects | select(.app_id? == "{APPLICATION_BUS_NAME}" and .visible == true)] | length > 0')
    )


def focused_prompt_check():
    return sway_tree_check(
        f'[.. | objects | select(.focused? == true and ((.name // "") | contains("{PASSWORD_PROMPT_TITLE}")))] | length > 0'
    )


def wait_prompt_closed():
    wait_as_sample_user(
        sway_tree_check(
            f'[.. | objects | select(.pid? != null and ((.name // "") | contains("{PASSWORD_PROMPT_TITLE}")))] | length == 0'
        )
    )


def type_into_prompt(typed_password):
    time.sleep(PROMPT_SETTLE_SECONDS)
    machine.succeed(as_sample_user(f"ydotool type --key-delay 20 {shlex.quote(typed_password)}"))
    machine.succeed(as_sample_user(f"ydotool key {ENTER_KEY}"))


def answer_password_prompt(typed_password=SAMPLE_PASSWORD):
    wait_as_sample_user(focused_prompt_check())
    type_into_prompt(typed_password)


def answer_every_password_prompt():
    answer_password_prompt()
    wait_prompt_closed()
    while holds_as_sample_user_within(focused_prompt_check(), FOLLOW_UP_PROMPT_WAIT):
        type_into_prompt(SAMPLE_PASSWORD)
        wait_prompt_closed()


def answer_password_prompts_if_asked():
    if holds_as_sample_user_within(focused_prompt_check(), FOLLOW_UP_PROMPT_WAIT):
        answer_every_password_prompt()


def dismiss_password_prompt():
    wait_as_sample_user(focused_prompt_check())
    time.sleep(PROMPT_SETTLE_SECONDS)
    machine.succeed(as_sample_user(f"ydotool key {ESCAPE_KEY}"))
    wait_prompt_closed()


def wait_fake_internet_requests(route_name, request_count, timeout=SHORT_WAIT):
    wait_as_sample_user(fake_internet_request_count_check(route_name, f">= {request_count}"), timeout)


def fake_internet_request_count_check(route_name, count_comparison):
    jq_filter = f'[.[] | select(.route_name == "{route_name}")] | length {count_comparison}'
    return f"curl --fail --silent --show-error {REQUEST_LOG_ADDRESS} | jq -e {shlex.quote(jq_filter)}"


def assert_fake_internet_requests(route_name, request_count):
    machine.succeed(as_sample_user(fake_internet_request_count_check(route_name, f"== {request_count}")))


def unit_found_line_count(unit_name, file_path):
    return int(
        machine.succeed(
            f"journalctl --no-pager -o cat -u {unit_name} | grep -F -- {shlex.quote(file_path)} | grep -c 'FOUND$' || true"
        ).strip()
    )


def assert_found_lines_stay(unit_name, file_path, quiet_seconds):
    settled_count = unit_found_line_count(unit_name, file_path)
    time.sleep(quiet_seconds)
    final_count = unit_found_line_count(unit_name, file_path)
    assert final_count == settled_count, f"{file_path} kept producing detections: {settled_count} -> {final_count}"


def journal_cursor_time():
    return machine.succeed("date +%s").strip()


def wait_unit_journal_since(unit_name, since_time, wanted_text, timeout=LONG_WAIT):
    machine.wait_until_succeeds(
        f"journalctl --no-pager -o cat -u {unit_name} --since @{since_time} | grep -F -- {shlex.quote(wanted_text)} > /dev/null",
        timeout=timeout,
    )


def sample_sha256(sample_file_name):
    return machine.succeed(f"sha256sum {shlex.quote(f'{SAMPLES_DIRECTORY}/{sample_file_name}')}").split()[0]
