SAMPLE_HOME = "/home/sample-user"
DOWNLOADS = f"{SAMPLE_HOME}/Downloads"
DOCUMENTS = f"{SAMPLE_HOME}/Documents"
ON_ACCESS_UNIT = "clamav-clamonacc.service"
BLOCKED_INVOICE = f"{DOWNLOADS}/invoice.pdf.exe"
THROWAWAY_DOWNLOAD = f"{DOWNLOADS}/throwaway.exe"
DOWNLOAD_WHILE_CLOSED = f"{DOWNLOADS}/while-closed.exe"
TEAM_SHARE_INVOICE = "/srv/team-share/invoice.pdf.exe"
NON_UTF8_DOCUMENT = f"{DOCUMENTS}/r\\351sum\\351-copy.exe"
FIXTURE_SIGNATURE_ADDRESS = "https://signatures.fixture.test/lazaret-fixture.hdb"
ALERT_QUIET_SECONDS = 8
SUMMARY_QUIET_SECONDS = 10
REPEATED_UPLOAD_QUIET_SECONDS = 5


def desktop_step(step_name):
    journey_step("desktop-user", step_name)


with subtest("the fake internet answers over TLS and Lazaret starts through the module"):
    wait_as_sample_user(
        f"curl --fail --silent {FIXTURE_SIGNATURE_ADDRESS} | grep -q Win.Fixture.Agent-1"
    )
    desktop_step("clear-fake-internet-log")
    wait_lazaret_service()

with subtest("logging in starts Lazaret through the module, without a window"):
    desktop_step("check-started-without-window")

with subtest("on-access scanning is ready"):
    restart_time = journal_cursor_time()
    machine.succeed(f"systemctl restart {ON_ACCESS_UNIT}")
    wait_unit_journal_since(ON_ACCESS_UNIT, restart_time, "ClamInotif: watching")

with subtest("a downloaded invoice is blocked and raises one urgent alert"):
    desktop_step("place-invoice-download")
    wait_blocked(BLOCKED_INVOICE)
    wait_notification(BLOCKED_INVOICE)
    desktop_step("check-invoice-alert")
    assert_found_lines_stay(ON_ACCESS_UNIT, BLOCKED_INVOICE, ALERT_QUIET_SECONDS)
    wait_tray_status("NeedsAttention")

with subtest("the alert opens the detection, and Look Up sends MalwareBazaar only the signature name"):
    invoke_latest_notification()
    wait_lazaret_window()
    desktop_step("look-up-signature-while-bazaar-refuses")
    wait_fake_internet_requests("bazaar_get_clamavinfo", 1)
    desktop_step("check-signature-look-up")

with subtest("quarantining from the timeline neutralises the file"):
    desktop_step("quarantine-from-timeline")
    wait_gone(BLOCKED_INVOICE)
    wait_tray_status("Active")
    desktop_step("check-timeline-quarantine")

with subtest("the tray action opens the Detections page"):
    desktop_step("open-detections-from-tray")

with subtest("deleting takes two choices and withdraws the alert that is still showing"):
    dismiss_notifications()
    desktop_step("place-throwaway-download")
    wait_blocked(THROWAWAY_DOWNLOAD)
    wait_notification(THROWAWAY_DOWNLOAD)
    desktop_step("delete-throwaway-download")
    wait_gone(THROWAWAY_DOWNLOAD)
    wait_notification_withdrawn(THROWAWAY_DOWNLOAD)
    wait_tray_status("Active")

with subtest("a file a colleague put on the team share is blocked when it is opened"):
    dismiss_notifications()
    desktop_step("colleague-places-invoice-on-team-share")
    wait_blocked(TEAM_SHARE_INVOICE)
    wait_notification(TEAM_SHARE_INVOICE)

with subtest("a manual scan of Documents finds the archive, the odd name, the false positive and the toolbar"):
    desktop_step("scan-and-quarantine-documents")
    for moved_document in ("holiday photos.zip", "payroll-macro.docm", "toolbar-setup.exe"):
        wait_gone(f"{DOCUMENTS}/{moved_document}")
    wait_gone(NON_UTF8_DOCUMENT)
    desktop_step("check-documents-quarantined")

with subtest("uploading the invoice to MalwareBazaar names it by its hash and is never repeated"):
    desktop_step("upload-invoice-to-bazaar")
    wait_fake_internet_requests("bazaar_upload", 1)
    desktop_step("check-invoice-upload-and-upload-again")
    time.sleep(REPEATED_UPLOAD_QUIET_SECONDS)
    assert_fake_internet_requests("bazaar_upload", 1)

with subtest("a scan result's menu offers working actions"):
    desktop_step("ignore-detection-through-result-menu")

with subtest("Update Now reports a failure while the internet silently drops every packet"):
    desktop_step("start-update-over-dropping-network")
    answer_every_password_prompt()
    desktop_step("check-update-failed")

with subtest("Update Now fetches the fixed signatures and keeps the abuse.ch key out of the UI"):
    desktop_step("start-update-with-wrong-urlhaus-digest")
    answer_password_prompts_if_asked()
    desktop_step("check-update-installed-signatures")

with subtest("detections missed while closed are summarised once at the next start"):
    dismiss_notifications()
    machine.succeed(as_sample_user("systemctl --user stop lazaret.service"))
    desktop_step("place-download-while-closed")
    wait_blocked(DOWNLOAD_WHILE_CLOSED)
    machine.wait_until_succeeds(
        f"journalctl --no-pager -o cat -u {ON_ACCESS_UNIT} | grep -F {DOWNLOAD_WHILE_CLOSED} | grep 'FOUND$' > /dev/null",
        timeout=SHORT_WAIT,
    )
    machine.succeed(as_sample_user("systemctl --user start lazaret.service"))
    wait_lazaret_service()
    wait_any_notification()
    desktop_step("check-missed-detections-summary")
    assert_found_lines_stay(ON_ACCESS_UNIT, DOWNLOAD_WHILE_CLOSED, SUMMARY_QUIET_SECONDS)

with subtest("neither API key was ever written to Lazaret's data directory"):
    desktop_step("check-api-keys-never-stored")

copy_journey_artifacts()
