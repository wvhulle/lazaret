// @generated automatically by Diesel CLI.

diesel::table! {
    activity_entries (entry_id) {
        entry_id -> BigInt,
        started_at_unix -> BigInt,
        activity_status -> Text,
        duration_millis -> BigInt,
        activity_output -> Text,
    }
}

diesel::table! {
    background_detections (file_path, signature_name) {
        file_path -> Binary,
        signature_name -> Text,
        detection_id -> BigInt,
        detection_sources -> Text,
        first_seen_unix -> BigInt,
        last_seen_unix -> BigInt,
        sighting_count -> BigInt,
    }
}

diesel::table! {
    clamav_review_settlements (content_sha256, submission_service, submission_kind) {
        content_sha256 -> Text,
        submission_service -> Text,
        submission_kind -> Text,
        submission_status -> Text,
    }
}

diesel::table! {
    detection_journal_position (position_row) {
        position_row -> BigInt,
        journal_cursor -> Text,
    }
}

diesel::table! {
    detection_resolutions (file_path, signature_name) {
        file_path -> Binary,
        signature_name -> Text,
        resolution_kind -> Text,
        resolved_at_unix -> BigInt,
    }
}

diesel::table! {
    false_positive_signatures (content_sha256, submission_service, submission_kind) {
        content_sha256 -> Text,
        submission_service -> Text,
        submission_kind -> Text,
        submission_status -> Text,
        reported_signature -> Text,
    }
}

diesel::table! {
    file_contents (content_sha256) {
        content_sha256 -> Text,
        byte_size -> BigInt,
    }
}

diesel::table! {
    ignored_signatures (signature_name) {
        signature_name -> Text,
        ignored_at_unix -> BigInt,
    }
}

diesel::table! {
    pending_payload_hashes (quarantine_path) {
        quarantine_path -> Binary,
        content_sha256 -> Text,
    }
}

diesel::table! {
    pending_signatures (quarantine_path) {
        quarantine_path -> Binary,
        signature_name -> Text,
    }
}

diesel::table! {
    quarantine (entry_id) {
        entry_id -> BigInt,
        original_path -> Binary,
        quarantine_path -> Binary,
        content_sha256 -> Text,
        detection_date -> Text,
        original_permissions -> BigInt,
    }
}

diesel::table! {
    quarantine_pending (quarantine_path) {
        quarantine_path -> Binary,
        original_path -> Binary,
        byte_size -> BigInt,
        original_permissions -> BigInt,
    }
}

diesel::table! {
    quarantine_signatures (entry_id) {
        entry_id -> BigInt,
        signature_name -> Text,
    }
}

diesel::table! {
    scan_activities (entry_id) {
        entry_id -> BigInt,
        activity_status -> Text,
        scan_origin -> Text,
    }
}

diesel::table! {
    scan_activity_targets (entry_id, target_position) {
        entry_id -> BigInt,
        target_position -> BigInt,
        target_path -> Text,
    }
}

diesel::table! {
    scan_inspections (entry_id) {
        entry_id -> BigInt,
        activity_status -> Text,
        inspected_file_count -> BigInt,
    }
}

diesel::table! {
    scan_threat_counts (entry_id) {
        entry_id -> BigInt,
        activity_status -> Text,
        threat_count -> BigInt,
    }
}

diesel::table! {
    settled_database_versions (content_sha256, submission_service, submission_kind) {
        content_sha256 -> Text,
        submission_service -> Text,
        submission_kind -> Text,
        settled_database_version -> BigInt,
    }
}

diesel::table! {
    submissions (content_sha256, submission_service, submission_kind) {
        content_sha256 -> Text,
        submission_service -> Text,
        submission_kind -> Text,
        file_name -> Text,
        submitted_at_unix -> BigInt,
        submission_status -> Text,
    }
}

diesel::table! {
    trusted_contents (content_sha256) {
        content_sha256 -> Text,
        trusted_at_unix -> BigInt,
    }
}

diesel::table! {
    upload_refusals (content_sha256, submission_service, submission_kind) {
        content_sha256 -> Text,
        submission_service -> Text,
        submission_kind -> Text,
        submission_status -> Text,
        refusal_reason -> Text,
    }
}

diesel::table! {
    virustotal_analyses (content_sha256, submission_service, submission_kind) {
        content_sha256 -> Text,
        submission_service -> Text,
        submission_kind -> Text,
        submission_status -> Text,
        analysis_id -> Text,
    }
}

diesel::table! {
    virustotal_verdicts (content_sha256, submission_service, submission_kind) {
        content_sha256 -> Text,
        submission_service -> Text,
        submission_kind -> Text,
        submission_status -> Text,
        malicious_count -> BigInt,
        engine_count -> BigInt,
    }
}

diesel::joinable!(pending_payload_hashes -> quarantine_pending (quarantine_path));
diesel::joinable!(pending_signatures -> quarantine_pending (quarantine_path));
diesel::joinable!(quarantine -> file_contents (content_sha256));
diesel::joinable!(quarantine_signatures -> quarantine (entry_id));
diesel::joinable!(scan_activity_targets -> scan_activities (entry_id));
diesel::joinable!(trusted_contents -> file_contents (content_sha256));

diesel::allow_tables_to_appear_in_same_query!(
    activity_entries,
    background_detections,
    clamav_review_settlements,
    detection_journal_position,
    detection_resolutions,
    false_positive_signatures,
    file_contents,
    ignored_signatures,
    pending_payload_hashes,
    pending_signatures,
    quarantine,
    quarantine_pending,
    quarantine_signatures,
    scan_activities,
    scan_activity_targets,
    scan_inspections,
    scan_threat_counts,
    settled_database_versions,
    submissions,
    trusted_contents,
    upload_refusals,
    virustotal_analyses,
    virustotal_verdicts,
);
