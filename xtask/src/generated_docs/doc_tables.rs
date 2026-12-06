use std::collections::BTreeMap;

use serde::Deserialize;

#[derive(Debug, Deserialize)]
pub struct SettingsSchemaList {
    pub schema: SettingsSchema,
}

#[derive(Debug, Deserialize)]
pub struct SettingsSchema {
    #[serde(rename = "key")]
    pub settings_keys: Vec<SettingsKey>,
}

#[derive(Debug, Deserialize)]
pub struct SettingsKey {
    #[serde(rename = "@name")]
    pub key_name: String,
    pub default: String,
    pub summary: String,
}

#[derive(Debug, Deserialize)]
pub struct LiteralExpression {
    pub text: String,
}

#[derive(Debug, Deserialize)]
pub struct DocumentedOption {
    pub description: String,
    #[serde(rename = "type")]
    pub option_type: String,
    pub default: Option<LiteralExpression>,
}

pub type DocumentedOptions = BTreeMap<String, DocumentedOption>;

fn table_cell(cell_text: &str) -> String {
    cell_text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace('|', "\\|")
}

fn code_cell(code_text: &str) -> String {
    format!("`{}`", table_cell(code_text))
}

pub fn preferences_table(settings_schema: &SettingsSchema) -> String {
    let table_rows: Vec<_> = settings_schema
        .settings_keys
        .iter()
        .map(|settings_key| {
            format!(
                "| {} | {} | {} |",
                code_cell(&settings_key.key_name),
                code_cell(&settings_key.default),
                table_cell(&settings_key.summary)
            )
        })
        .collect();
    format!(
        "| Key | Default | Meaning |\n|---|---|---|\n{}",
        table_rows.join("\n")
    )
}

pub fn options_table(documented_options: &DocumentedOptions) -> String {
    let table_rows: Vec<_> = documented_options
        .iter()
        .map(|(option_name, documented_option)| {
            let default_cell = documented_option
                .default
                .as_ref()
                .map_or_else(|| "none".to_owned(), |default_value| code_cell(&default_value.text));
            format!(
                "| {} | {} | {} | {} |",
                code_cell(option_name),
                table_cell(&documented_option.option_type),
                default_cell,
                table_cell(&documented_option.description)
            )
        })
        .collect();
    format!(
        "| Option | Type | Default | Meaning |\n|---|---|---|---|\n{}",
        table_rows.join("\n")
    )
}

pub fn tunable_settings_list(setting_names_text: &str) -> String {
    let setting_names: Vec<_> = setting_names_text
        .lines()
        .filter(|setting_name| !setting_name.is_empty())
        .map(code_cell)
        .collect();
    setting_names.join(", ")
}

pub fn command_line_help(help_output: &str) -> String {
    format!("```text\n{}\n```", help_output.trim_end())
}
