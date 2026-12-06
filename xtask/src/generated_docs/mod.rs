mod doc_tables;

use std::{
    fs, io,
    path::{Path, PathBuf},
    process::{Command, ExitStatus},
};

use crate::generated_docs::doc_tables::{
    DocumentedOptions, SettingsSchemaList, command_line_help, options_table, preferences_table,
    tunable_settings_list,
};

const SETTINGS_SCHEMA_PATH: &str =
    "data/desktop_integration/page.codeberg.wvhulle.Lazaret.gschema.xml";
const TUNABLE_SETTINGS_PATH: &str = "clamd_configuration/setting_lists/tunable-clamd-settings.txt";
const USAGE_DOC_PATH: &str = "docs/usage.md";
const NIXOS_DOC_PATH: &str = "docs/install/nixos.md";
const SOURCE_INSTALL_DOC_PATH: &str = "docs/install/from-source.md";

#[derive(Debug, clap::Args)]
pub struct GeneratedDocsInputs {
    #[arg(long, default_value = ".")]
    repository_root: PathBuf,
    #[arg(long)]
    nixos_options_json: PathBuf,
    #[arg(long)]
    home_manager_options_json: PathBuf,
    #[arg(long)]
    lazaret_program: PathBuf,
}

#[derive(Debug, thiserror::Error)]
pub enum GeneratedDocsFailure {
    #[error("{doc_path} has no `{marker}` line")]
    MarkerMissing {
        doc_path: &'static str,
        marker: String,
    },
    #[error("{doc_path} has `{marker}` more than once")]
    MarkerRepeated {
        doc_path: &'static str,
        marker: String,
    },
    #[error("{doc_path} closes the generated section {section_name} before opening it")]
    MarkersOutOfOrder {
        doc_path: &'static str,
        section_name: &'static str,
    },
    #[error("could not read a generated docs input: {0}")]
    InputUnreadable(#[from] io::Error),
    #[error("the option documentation is not valid JSON: {0}")]
    OptionsUnreadable(#[from] serde_json::Error),
    #[error("the settings schema is not valid: {0}")]
    SchemaUnreadable(#[from] quick_xml::DeError),
    #[error("lazaret --help printed text that is not UTF-8: {0}")]
    HelpOutputNotText(#[from] std::string::FromUtf8Error),
    #[error("lazaret --help failed with {exit_status}")]
    HelpCommandFailed { exit_status: ExitStatus },
}

struct GeneratedSection {
    doc_path: &'static str,
    section_name: &'static str,
    section_markdown: String,
}

fn section_marker(section_name: &str, marker_edge: &str) -> String {
    format!("<!-- generated:{section_name}:{marker_edge} -->")
}

fn marker_position(
    doc_markdown: &str,
    doc_path: &'static str,
    marker: String,
) -> Result<usize, GeneratedDocsFailure> {
    let Some(marker_start) = doc_markdown.find(&marker) else {
        return Err(GeneratedDocsFailure::MarkerMissing { doc_path, marker });
    };
    if doc_markdown.matches(&marker).count() > 1 {
        return Err(GeneratedDocsFailure::MarkerRepeated { doc_path, marker });
    }
    Ok(marker_start + marker.len())
}

fn spliced_markdown(
    doc_markdown: &str,
    generated_section: &GeneratedSection,
) -> Result<String, GeneratedDocsFailure> {
    let start_marker = section_marker(generated_section.section_name, "start");
    let end_marker = section_marker(generated_section.section_name, "end");
    let content_start = marker_position(doc_markdown, generated_section.doc_path, start_marker)?;
    let end_marker_length = end_marker.len();
    let content_end =
        marker_position(doc_markdown, generated_section.doc_path, end_marker)? - end_marker_length;
    if content_end < content_start {
        return Err(GeneratedDocsFailure::MarkersOutOfOrder {
            doc_path: generated_section.doc_path,
            section_name: generated_section.section_name,
        });
    }
    Ok(format!(
        "{}\n\n{}\n\n{}",
        &doc_markdown[..content_start],
        generated_section.section_markdown,
        &doc_markdown[content_end..]
    ))
}

fn english_help_output(lazaret_program: &Path) -> Result<String, GeneratedDocsFailure> {
    let help_output = Command::new(lazaret_program)
        .arg("--help")
        .env("LANGUAGE", "en")
        .env("LC_ALL", "C.UTF-8")
        .output()?;
    if !help_output.status.success() {
        return Err(GeneratedDocsFailure::HelpCommandFailed {
            exit_status: help_output.status,
        });
    }
    Ok(String::from_utf8(help_output.stdout)?)
}

fn documented_options(options_json: &Path) -> Result<DocumentedOptions, GeneratedDocsFailure> {
    Ok(serde_json::from_str(&fs::read_to_string(options_json)?)?)
}

fn generated_sections(
    docs_inputs: &GeneratedDocsInputs,
) -> Result<Vec<GeneratedSection>, GeneratedDocsFailure> {
    let repository_root = &docs_inputs.repository_root;
    let schema_list: SettingsSchemaList = quick_xml::de::from_str(&fs::read_to_string(
        repository_root.join(SETTINGS_SCHEMA_PATH),
    )?)?;
    let tunable_settings = tunable_settings_list(&fs::read_to_string(
        repository_root.join(TUNABLE_SETTINGS_PATH),
    )?);
    Ok(vec![
        GeneratedSection {
            doc_path: USAGE_DOC_PATH,
            section_name: "command-line",
            section_markdown: command_line_help(&english_help_output(
                &docs_inputs.lazaret_program,
            )?),
        },
        GeneratedSection {
            doc_path: USAGE_DOC_PATH,
            section_name: "preferences",
            section_markdown: preferences_table(&schema_list.schema),
        },
        GeneratedSection {
            doc_path: NIXOS_DOC_PATH,
            section_name: "nixos-options",
            section_markdown: options_table(&documented_options(&docs_inputs.nixos_options_json)?),
        },
        GeneratedSection {
            doc_path: NIXOS_DOC_PATH,
            section_name: "home-manager-options",
            section_markdown: options_table(&documented_options(
                &docs_inputs.home_manager_options_json,
            )?),
        },
        GeneratedSection {
            doc_path: NIXOS_DOC_PATH,
            section_name: "tunable-settings",
            section_markdown: tunable_settings.clone(),
        },
        GeneratedSection {
            doc_path: SOURCE_INSTALL_DOC_PATH,
            section_name: "tunable-settings",
            section_markdown: tunable_settings,
        },
    ])
}

pub fn update_generated_docs(
    docs_inputs: &GeneratedDocsInputs,
) -> Result<(), GeneratedDocsFailure> {
    generated_sections(docs_inputs)?
        .iter()
        .try_for_each(|generated_section| {
            let doc_file = docs_inputs.repository_root.join(generated_section.doc_path);
            let current_markdown = fs::read_to_string(&doc_file)?;
            Ok(fs::write(
                &doc_file,
                spliced_markdown(&current_markdown, generated_section)?,
            )?)
        })
}
