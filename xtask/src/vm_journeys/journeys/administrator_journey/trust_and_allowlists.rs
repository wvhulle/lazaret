use super::LONG_WAIT;
use crate::vm_journeys::harness::{
    fixture_corpus::FixtureSample,
    journey_progress::SAMPLE_HOME,
    lazaret_application::{ApplicationPage, scan_with_lazaret, show_page},
    quarantine_page::open_quarantine_entry,
    session_widgets::{SessionWidgets, button, in_alert, in_row, row_titled},
    sway_windows::take_screenshot,
    ui_messages::{MessageCatalog, findings, widgets},
};

const FOREIGN_ALLOWLIST: &str = "local.fp";
const IGNORED_SIGNATURE: &str = "Doc.Fixture.FalsePositive-1";

fn quarantine_in_documents(session_widgets: &SessionWidgets, quarantined_sample: FixtureSample) {
    let quarantined_copy = format!("{SAMPLE_HOME}/Documents/{}", quarantined_sample.file_name());
    quarantined_sample.place_at(&quarantined_copy);
    scan_with_lazaret(&[&quarantined_copy]);
    session_widgets.press_within(
        &button(widgets::quarantine_all(
            &MessageCatalog::source_language(),
            1,
        )),
        LONG_WAIT,
    );
    session_widgets.press(&in_alert(
        button(widgets::quarantine_label(&MessageCatalog::source_language())),
        widgets::move_quarantine(&MessageCatalog::source_language()),
    ));
}

pub fn check_allowlists_for_all_users(session_widgets: &SessionWidgets) {
    show_page(ApplicationPage::TrustedDetections);
    session_widgets.await_shown(&row_titled(IGNORED_SIGNATURE));
    session_widgets.await_shown(&row_titled(FOREIGN_ALLOWLIST));
    take_screenshot("allowlists_for_all_users");
}

pub fn report_ignored_detection_again(session_widgets: &SessionWidgets) {
    session_widgets.press(&in_row(
        button(findings::remove_tooltip(&MessageCatalog::source_language())),
        IGNORED_SIGNATURE,
    ));
    session_widgets.press(&in_alert(
        button(widgets::report_again_button(
            &MessageCatalog::source_language(),
        )),
        widgets::report_detection_again_heading(&MessageCatalog::source_language()),
    ));
}

pub fn quarantine_invoice_in_documents(session_widgets: &SessionWidgets) {
    quarantine_in_documents(session_widgets, FixtureSample::EicarInvoice);
}

pub fn ask_to_trust_invoice_for_all_users(session_widgets: &SessionWidgets) {
    open_quarantine_entry(session_widgets, "invoice", FixtureSample::EicarInvoice);
    session_widgets.press(&button(findings::trust_label(
        &MessageCatalog::source_language(),
    )));
    session_widgets.press(&in_alert(
        button(widgets::trust_for_all_users_button(
            &MessageCatalog::source_language(),
        )),
        widgets::trust_file_heading(&MessageCatalog::source_language()),
    ));
    take_screenshot("trust_password_prompt");
}

pub fn check_invoice_trusted_for_all_users(session_widgets: &SessionWidgets) {
    show_page(ApplicationPage::TrustedDetections);
    session_widgets.await_shown(&row_titled(FixtureSample::EicarInvoice.content_sha256()));
    take_screenshot("trusted_for_all_users");
}

pub fn stop_trusting_invoice_for_all_users(session_widgets: &SessionWidgets) {
    session_widgets.press(&in_row(
        button(findings::remove_tooltip(&MessageCatalog::source_language())),
        FixtureSample::EicarInvoice.content_sha256(),
    ));
    session_widgets.press(&in_alert(
        button(widgets::stop_trusting_button(
            &MessageCatalog::source_language(),
        )),
        widgets::stop_trusting_file_heading(&MessageCatalog::source_language()),
    ));
}

pub fn quarantine_payroll_in_documents(session_widgets: &SessionWidgets) {
    quarantine_in_documents(session_widgets, FixtureSample::PayrollDocument);
}

pub fn promote_payroll_trust_to_all_users(session_widgets: &SessionWidgets) {
    let document_sha256 = FixtureSample::PayrollDocument.content_sha256();
    open_quarantine_entry(session_widgets, "payroll", FixtureSample::PayrollDocument);
    session_widgets.press(&button(findings::trust_label(
        &MessageCatalog::source_language(),
    )));
    session_widgets.press(&in_alert(
        button(widgets::trust_for_me_button(
            &MessageCatalog::source_language(),
        )),
        widgets::trust_file_heading(&MessageCatalog::source_language()),
    ));
    show_page(ApplicationPage::TrustedDetections);
    session_widgets.await_shown(&row_titled(document_sha256.clone()));
    session_widgets.press(&in_row(
        button(findings::trust_for_all_users_tooltip(
            &MessageCatalog::source_language(),
        )),
        document_sha256,
    ));
    session_widgets.press(&in_alert(
        button(widgets::trust_for_all_users_button(
            &MessageCatalog::source_language(),
        )),
        widgets::trust_file_heading(&MessageCatalog::source_language()),
    ));
}
