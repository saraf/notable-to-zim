use chrono::{DateTime, Local, Utc, TimeZone};
use clap::{Arg, Command};
use regex::Regex;
use serde::Deserialize;
use std::collections::HashSet;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process;
use tempfile::TempDir;
use unicode_normalization::UnicodeNormalization;

#[derive(Debug, Clone, Copy, PartialEq)]
enum ImportStatus {
    Success,
    Skipped,
    Error,
}

#[derive(Debug, Clone, Copy, PartialEq, PartialOrd)]
enum LogLevel {
    Debug = 1,
    Info = 2,
    Warning = 3,
    Error = 4,
}

impl std::str::FromStr for LogLevel {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.to_uppercase().as_str() {
            "DEBUG" => Ok(LogLevel::Debug),
            "INFO" => Ok(LogLevel::Info),
            "WARNING" => Ok(LogLevel::Warning),
            "ERROR" => Ok(LogLevel::Error),
            _ => Err(format!("Invalid log level: {}", s)),
        }
    }
}

#[derive(Debug, Deserialize)]
struct NotableMetadata {
    title: Option<String>,
    tags: Option<Vec<String>>,
    created: Option<String>,
    modified: Option<String>,
}

struct Logger {
    log_file: Option<PathBuf>,
    log_level: LogLevel,
}

impl Logger {
    fn new(log_file: Option<PathBuf>, log_level: LogLevel) -> Self {
        Self { log_file, log_level }
    }

    fn log(&self, message: &str, level: LogLevel) {
        let timestamp = Utc::now().to_rfc3339();
        let formatted = format!("[{:?}] {} {}", level, timestamp, message);

        if level >= self.log_level {
            println!("{}", formatted);
        }

        if let Some(log_file) = &self.log_file {
            if let Ok(mut file) = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(log_file)
            {
                let _ = writeln!(file, "{} {}", timestamp, formatted);
            }
        }
    }

    fn error(&self, message: &str) {
        self.log(message, LogLevel::Error);
    }

    fn warning(&self, message: &str) {
        self.log(message, LogLevel::Warning);
    }

    fn info(&self, message: &str) {
        self.log(message, LogLevel::Info);
    }

    fn debug(&self, message: &str) {
        self.log(message, LogLevel::Debug);
    }
}

fn utc_to_local(utc_dt: DateTime<Utc>) -> DateTime<Local> {
    utc_dt.with_timezone(&Local)
}

fn slugify(s: &str, dest_dir: &Path, used_slugs: &mut HashSet<String>) -> String {
    let mut base_slug = s.to_lowercase();
    
    // Replace non-word characters (except spaces and hyphens)
    let non_word_re = Regex::new(r"[^\w\s-]").unwrap();
    base_slug = non_word_re.replace_all(&base_slug, "").to_string();
    
    // Replace whitespace with underscores
    let whitespace_re = Regex::new(r"\s+").unwrap();
    base_slug = whitespace_re.replace_all(&base_slug, "_").to_string();
    
    base_slug = base_slug.trim_matches(|c| c == '_' || c == '-').to_string();
    
    if base_slug.is_empty() {
        base_slug = "untitled".to_string();
    }

    let note_path = dest_dir.join(format!("{}.txt", base_slug));
    if !note_path.exists() && !used_slugs.contains(&base_slug) {
        used_slugs.insert(base_slug.clone());
        return base_slug;
    }

    let mut counter = 1;
    let mut slug = format!("{}_{}", base_slug, counter);
    while dest_dir.join(format!("{}.txt", slug)).exists() || used_slugs.contains(&slug) {
        counter += 1;
        slug = format!("{}_{}", base_slug, counter);
    }
    used_slugs.insert(slug.clone());
    slug
}

fn ensure_dir(path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    fs::create_dir_all(path)?;
    Ok(())
}

fn parse_yaml_front_matter(content: &str) -> Result<(String, NotableMetadata), Box<dyn std::error::Error>> {
    if content.starts_with("---") {
        let parts: Vec<&str> = content.splitn(3, "---").collect();
        if parts.len() >= 3 {
            let yaml_content = parts[1].trim();
            let body = parts[2].trim_start_matches('\n');
            let metadata: NotableMetadata = serde_yaml::from_str(yaml_content)
                .unwrap_or_else(|_| NotableMetadata {
                    title: None,
                    tags: None,
                    created: None,
                    modified: None,
                });
            return Ok((body.to_string(), metadata));
        }
    }
    
    Ok((content.to_string(), NotableMetadata {
        title: None,
        tags: None,
        created: None,
        modified: None,
    }))
}

fn parse_timestamp(timestamp_str: &str) -> Option<DateTime<Utc>> {
    // Try parsing ISO 8601 format first
    if let Ok(dt) = DateTime::parse_from_rfc3339(timestamp_str) {
        return Some(dt.with_timezone(&Utc));
    }

    // Try parsing without timezone (assume UTC)
    if let Ok(naive_dt) = chrono::NaiveDateTime::parse_from_str(timestamp_str, "%Y-%m-%dT%H:%M:%S") {
        return Some(Utc.from_utc_datetime(&naive_dt));
    }

    // Try other common formats
    let formats = [
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%d",
        "%m/%d/%Y",
        "%d/%m/%Y",
    ];

    for format in &formats {
        if let Ok(naive_dt) = chrono::NaiveDateTime::parse_from_str(timestamp_str, format) {
            return Some(Utc.from_utc_datetime(&naive_dt));
        }
        if let Ok(naive_date) = chrono::NaiveDate::parse_from_str(timestamp_str, format) {
            return Some(Utc.from_utc_datetime(&naive_date.and_hms_opt(0, 0, 0)?));
        }
    }

    None
}

fn get_file_date(
    md_file: &Path,
    metadata: &NotableMetadata,
    date_type: &str,
    logger: &Logger,
) -> DateTime<Utc> {
    let timestamp_str = match date_type {
        "created" => metadata.created.as_ref(),
        "modified" => metadata.modified.as_ref(),
        _ => None,
    };

    if let Some(ts_str) = timestamp_str {
        if let Some(parsed) = parse_timestamp(ts_str) {
            return parsed;
        }
    }

    // Fallback to file system timestamp
    if let Ok(metadata) = fs::metadata(md_file) {
        if let Ok(modified) = metadata.modified() {
            return DateTime::from(modified);
        }
    }

    logger.error(&format!("Cannot access timestamp for {:?}", md_file));
    Utc::now()
}

fn needs_update(
    md_file: &Path,
    note_file: &Path,
    metadata: &NotableMetadata,
    logger: &Logger,
) -> bool {
    if !note_file.exists() {
        return true;
    }

    let md_ts = get_file_date(md_file, metadata, "modified", logger);
    
    if let Ok(note_metadata) = fs::metadata(note_file) {
        if let Ok(note_modified) = note_metadata.modified() {
            let note_ts = DateTime::<Utc>::from(note_modified);
            return md_ts > note_ts;
        }
    }

    logger.error(&format!("Cannot access timestamp for {:?}", note_file));
    true
}

fn check_pandoc() -> bool {
    process::Command::new("pandoc")
        .args(&["--version"])
        .output()
        .map(|output| output.status.success())
        .unwrap_or(false)
}

fn run_pandoc(input_path: &Path, output_path: &Path, logger: &Logger) -> bool {
    let result = process::Command::new("pandoc")
        .args(&[
            "-f", "markdown-smart-yaml_metadata_block+lists_without_preceding_blankline",
            "-t", "zimwiki",
            input_path.to_str().unwrap(),
            "-o", output_path.to_str().unwrap(),
        ])
        .output();

    match result {
        Ok(output) if output.status.success() => true,
        Ok(output) => {
            logger.error(&format!("Pandoc conversion failed: {}", 
                String::from_utf8_lossy(&output.stderr)));
            false
        }
        Err(e) => {
            logger.error(&format!("Failed to run pandoc: {}", e));
            false
        }
    }
}

fn zim_header(title: &str) -> String {
    let created = Utc::now().format("%Y-%m-%d %H:%M:%S");
    format!(
        "Content-Type: text/x-zim-wiki\n\
         Wiki-Format: zim 0.6\n\
         Creation-Date: {}\n\
         \n\
         ====== {} ======\n",
        created, title
    )
}

fn format_journal_title(page_path: Option<&Path>, journal_date: Option<DateTime<Local>>) -> String {
    if let Some(date) = journal_date {
        return date.format("%A %d %b %Y").to_string();
    }

    if let Some(path) = page_path {
        let parts: Vec<&str> = path.components()
            .filter_map(|c| c.as_os_str().to_str())
            .collect();
        
        if parts.len() >= 3 {
            let year_str = parts[parts.len() - 3];
            let month_str = parts[parts.len() - 2];
            let day_str = parts[parts.len() - 1].replace(".txt", "");
            
            if let (Ok(year), Ok(month), Ok(day)) = (
                year_str.parse::<i32>(),
                month_str.parse::<u32>(),
                day_str.parse::<u32>(),
            ) {
                if let Some(date) = Local.with_ymd_and_hms(year, month, day, 0, 0, 0).single() {
                    return date.format("%A %d %b %Y").to_string();
                }
            }
        }
        
        return format!("Journal {}", path.file_stem().unwrap_or_default().to_string_lossy());
    }

    "Journal Entry".to_string()
}

fn create_journal_page(page_path: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let title = format_journal_title(Some(page_path), None);
    let content = zim_header(&title);
    fs::write(page_path, content)?;
    Ok(())
}

fn append_journal_link(
    page_path: &Path,
    title: &str,
    link: &str,
    journal_date: Option<DateTime<Local>>,
    section_title: &str,
    logger: &Logger,
) -> bool {
    let section_header = format!("===== {} =====", section_title);
    let link_line = format!("* [[{}|{}]]", link, title);
    let journal_title = format_journal_title(Some(page_path), journal_date);

    ensure_dir(page_path.parent().unwrap()).unwrap_or_else(|e| {
        logger.error(&format!("Failed to create directory: {}", e));
    });

    if !page_path.exists() {
        let content = format!("{}\n{}\n{}\n", zim_header(&journal_title), section_header, link_line);
        return fs::write(page_path, content).is_ok();
    }

    let content = match fs::read_to_string(page_path) {
        Ok(content) => content,
        Err(_) => {
            let content = format!("{}\n{}\n{}\n", zim_header(&journal_title), section_header, link_line);
            return fs::write(page_path, content).is_ok();
        }
    };

    // Check if link already exists
    if content.lines().any(|line| line.trim() == link_line.trim()) {
        return true;
    }

    // Check if section exists
    if content.contains(&section_header) {
        let mut lines: Vec<&str> = content.lines().collect();
        
        // Find the line with the section header
        for (i, line) in lines.iter().enumerate() {
            if line.trim() == section_header {
                // Find the end of the section (next header or end of file)
                let mut j = i + 1;
                while j < lines.len() && !lines[j].starts_with("=====") {
                    j += 1;
                }
                lines.insert(j, &link_line);
                let new_content = lines.join("\n") + "\n";
                return fs::write(page_path, new_content).is_ok();
            }
        }
    }

    // Append section and link
    let new_content = format!("{}\n\n{}\n{}\n", content.trim_end(), section_header, link_line);
    fs::write(page_path, new_content).is_ok()
}

fn create_tag_string_for_zim(tags: &[String]) -> String {
    if tags.is_empty() {
        return String::new();
    }

    let cleaned_tags: Vec<String> = tags
        .iter()
        .filter_map(|tag| {
            if tag.is_empty() {
                return None;
            }

            let mut tag = tag.clone();
            
            // If slash is present, use only last part
            if let Some(last_part) = tag.split('/').last() {
                tag = last_part.to_string();
            }

            // Remove quotes and apostrophes
            tag = tag.replace(['\'', '"'], "");
            
            // Normalize unicode characters
            tag = tag.nfkd().collect::<String>();
            tag = tag.trim().to_string();

            // Replace special characters with underscore
            let special_chars_re = Regex::new(r#"['"\.,;?!+&$%#\\*]"#).unwrap();
            tag = special_chars_re.replace_all(&tag, "_").to_string();
            tag = tag.replace(['-', ' ', '\''], "_");
            
            // Remove any remaining non-alphanumeric/underscore chars
            let clean_re = Regex::new(r"[^A-Za-z0-9_]").unwrap();
            tag = clean_re.replace_all(&tag, "").to_string();

            // Only add the tag if it contains at least one alphanumeric character
            if tag.chars().any(|c| c.is_alphanumeric()) {
                Some(format!("@{}", tag))
            } else {
                None
            }
        })
        .collect();

    if cleaned_tags.is_empty() {
        String::new()
    } else {
        cleaned_tags.join(" ")
    }
}

fn remove_duplicate_heading(content: &str, title: &str, slug: &str) -> String {
    let title_clean = title.trim();
    let slug_clean = slug.replace('_', " ");

    // Simple line-by-line approach to avoid regex escaping issues
    let lines: Vec<&str> = content.lines().collect();
    let mut result_lines = Vec::new();
    let mut skip_next_empty = false;

    for line in lines {
        let trimmed = line.trim();
        
        // Check if this is a level 1 heading that matches our title or slug
        if trimmed.starts_with("======") && trimmed.ends_with("======") {
            let heading_text = trimmed
                .strip_prefix("======")
                .and_then(|s| s.strip_suffix("======"))
                .map(|s| s.trim())
                .unwrap_or("");
            
            if heading_text.eq_ignore_ascii_case(title_clean) || 
               heading_text.eq_ignore_ascii_case(&slug_clean) {
                skip_next_empty = true;
                continue; // Skip this heading
            }
        }
        
        // Skip empty line after removed heading
        if skip_next_empty && trimmed.is_empty() {
            skip_next_empty = false;
            continue;
        }
        
        skip_next_empty = false;
        result_lines.push(line);
    }

    result_lines.join("\n").trim().to_string()
}

fn format_journal_link(date: DateTime<Utc>, link_type: &str, _logger: &Logger) -> String {
    let local_date = utc_to_local(date);
    let formatted_date = local_date.format("%Y:%m:%d");
    let journal_path = format!("Journal:{}", formatted_date);
    let display_text = format!("{} on {}", link_type, local_date.format("%B %d %Y"));
    format!("[[{}|{}]]", journal_path, display_text)
}

fn create_journal_links_section(
    created_date: Option<DateTime<Utc>>,
    modified_date: Option<DateTime<Utc>>,
    logger: &Logger,
) -> String {
    let mut links = Vec::new();

    if let Some(created) = created_date {
        let created_link = format_journal_link(created, "Created", logger);
        if !created_link.is_empty() {
            links.push(created_link);
        }
    }

    if let Some(modified) = modified_date {
        if Some(modified) != created_date {
            let modified_link = format_journal_link(modified, "Modified", logger);
            if !modified_link.is_empty() {
                links.push(modified_link);
            }
        }
    }

    if links.is_empty() {
        String::new()
    } else {
        let section_content: String = links
            .iter()
            .map(|link| format!("* {}", link))
            .collect::<Vec<_>>()
            .join("\n");
        format!("\n**Journal Links:**\n{}\n", section_content)
    }
}

fn calculate_journal_path(timestamp: DateTime<Utc>, journal_dir: &Path) -> PathBuf {
    let local_ts = utc_to_local(timestamp);
    let year = local_ts.format("%Y");
    let month = local_ts.format("%m");
    let day = local_ts.format("%d");
    journal_dir.join(year.to_string()).join(month.to_string()).join(format!("{}.txt", day))
}

fn create_zim_note(
    note_path: &Path,
    title: &str,
    content: &str,
    tags: &[String],
    created_date: Option<DateTime<Utc>>,
    modified_date: Option<DateTime<Utc>>,
    logger: &Logger,
) -> bool {
    let slug = note_path.file_stem().unwrap_or_default().to_string_lossy();
    let cleaned_content = remove_duplicate_heading(content, title, &slug);
    let journal_links = create_journal_links_section(created_date, modified_date, logger);
    let tags_str = create_tag_string_for_zim(tags);
    
    let header = zim_header(title);
    let full_content = format!("{}\n{}\n{}\n{}", header, tags_str, journal_links, cleaned_content);

    ensure_dir(note_path.parent().unwrap()).unwrap_or_else(|e| {
        logger.error(&format!("Failed to create directory: {}", e));
    });

    fs::write(note_path, full_content).is_ok()
}

fn import_md_file(
    md_file: &Path,
    raw_dir: &Path,
    journal_dir: &Path,
    temp_dir: &TempDir,
    used_slugs: &mut HashSet<String>,
    logger: &Logger,
) -> ImportStatus {
    let content = match fs::read_to_string(md_file) {
        Ok(content) => content,
        Err(e) => {
            logger.error(&format!("Could not read file {:?}: {}", md_file, e));
            return ImportStatus::Error;
        }
    };

    let (body, metadata) = match parse_yaml_front_matter(&content) {
        Ok((body, metadata)) => (body, metadata),
        Err(e) => {
            logger.error(&format!("Failed to parse YAML front matter for {:?}: {}", md_file, e));
            return ImportStatus::Error;
        }
    };

    let title = metadata.title
        .as_ref()
        .map(|s| s.as_str())
        .unwrap_or_else(|| md_file.file_stem().unwrap().to_str().unwrap());
    
    let tags = metadata.tags.clone().unwrap_or_default();

    // Extract dates
    let created_date = metadata.created
        .as_ref()
        .and_then(|s| parse_timestamp(s))
        .or_else(|| Some(get_file_date(md_file, &metadata, "created", logger)));
    
    let modified_date = metadata.modified
        .as_ref()
        .and_then(|s| parse_timestamp(s))
        .or_else(|| Some(get_file_date(md_file, &metadata, "modified", logger)));

    let slug = slugify(title, raw_dir, used_slugs);
    let note_file = raw_dir.join(format!("{}.txt", slug));

    if !needs_update(md_file, &note_file, &metadata, logger) {
        logger.info(&format!("Skipping {}: already up-to-date", md_file.file_name().unwrap().to_string_lossy()));
        return ImportStatus::Skipped;
    }

    logger.info(&format!("Importing {} as {}", 
        md_file.file_name().unwrap().to_string_lossy(),
        note_file.file_name().unwrap().to_string_lossy()));

    let temp_input = temp_dir.path().join(format!("{}.md", slug));
    let temp_output = temp_dir.path().join(format!("{}.txt", slug));

    if let Err(e) = fs::write(&temp_input, body) {
        logger.error(&format!("Failed to write temporary file: {}", e));
        return ImportStatus::Error;
    }

    if !run_pandoc(&temp_input, &temp_output, logger) {
        logger.error(&format!("Failed to convert {} with Pandoc", md_file.file_name().unwrap().to_string_lossy()));
        return ImportStatus::Error;
    }

    let zim_content = match fs::read_to_string(&temp_output) {
        Ok(content) => content,
        Err(e) => {
            logger.error(&format!("Failed to read pandoc output: {}", e));
            return ImportStatus::Error;
        }
    };

    if !create_zim_note(&note_file, title, &zim_content, &tags, created_date, modified_date, logger) {
        logger.error(&format!("Failed to create Zim note {:?}", note_file));
        return ImportStatus::Error;
    }

    // Create journal entries
    let mut journal_entries_created = Vec::new();

    if let Some(created) = created_date {
        let created_journal_page = calculate_journal_path(created, journal_dir);
        let local_created_date = utc_to_local(created);
        
        if append_journal_link(
            &created_journal_page,
            title,
            &format!("raw_ai_notes:{}", slug),
            Some(local_created_date),
            "AI Notes",
            logger,
        ) {
            journal_entries_created.push(format!("created ({})", local_created_date.format("%Y-%m-%d")));
            logger.debug(&format!("Added journal link for creation date: {:?}", created_journal_page));
        } else {
            logger.error(&format!("Failed to append journal link for creation date: {:?}", created_journal_page));
            return ImportStatus::Error;
        }
    }

    if let Some(modified) = modified_date {
        if Some(modified) != created_date {
            let modified_journal_page = calculate_journal_path(modified, journal_dir);
            let local_modified_date = utc_to_local(modified);
            
            if append_journal_link(
                &modified_journal_page,
                title,
                &format!("raw_ai_notes:{}", slug),
                Some(local_modified_date),
                "AI Notes",
                logger,
            ) {
                journal_entries_created.push(format!("modified ({})", local_modified_date.format("%Y-%m-%d")));
                logger.debug(&format!("Added journal link for modification date: {:?}", modified_journal_page));
            } else {
                logger.error(&format!("Failed to append journal link for modification date: {:?}", modified_journal_page));
                return ImportStatus::Error;
            }
        }
    }

    if !journal_entries_created.is_empty() {
        logger.info(&format!(
            "Created journal entries for {}: {}",
            note_file.file_name().unwrap().to_string_lossy(),
            journal_entries_created.join(", ")
        ));
    }

    ImportStatus::Success
}

pub fn main() -> Result<(), Box<dyn std::error::Error>> {
    let matches = Command::new("import_notable")
        .version("2.0")
        .about("Import Notable Markdown notes into a Zim Desktop Wiki notebook")
        .arg(
            Arg::new("notable-dir")
                .long("notable-dir")
                .value_name("PATH")
                .help("Path to Notable notes directory")
                .required(true)
        )
        .arg(
            Arg::new("zim-dir")
                .long("zim-dir")
                .value_name("PATH")
                .help("Path to Zim notebook directory")
                .required(true)
        )
        .arg(
            Arg::new("log-file")
                .long("log-file")
                .value_name("PATH")
                .help("Path to log file")
        )
        .arg(
            Arg::new("log-level")
                .long("log-level")
                .value_name("LEVEL")
                .help("Logging level")
                .value_parser(["DEBUG", "INFO", "WARNING", "ERROR"])
                .default_value("INFO")
        )
        .arg(
            Arg::new("dry-run")
                .long("dry-run")
                .help("Perform a dry run without writing files")
                .action(clap::ArgAction::SetTrue)
        )
        .get_matches();

    let notable_dir = PathBuf::from(matches.get_one::<String>("notable-dir").unwrap());
    let zim_dir = PathBuf::from(matches.get_one::<String>("zim-dir").unwrap());
    let log_file = matches.get_one::<String>("log-file").map(PathBuf::from);
    let log_level: LogLevel = matches.get_one::<String>("log-level").unwrap().parse()?;
    let dry_run = matches.get_flag("dry-run");

    let logger = Logger::new(log_file.clone(), log_level);

    if !notable_dir.exists() {
        logger.error(&format!("Notable directory does not exist: {:?}", notable_dir));
        process::exit(1);
    }

    if !zim_dir.exists() {
        logger.error(&format!("Zim directory does not exist: {:?}", zim_dir));
        process::exit(1);
    }

    if !check_pandoc() {
        logger.error("Pandoc is not installed or not found in PATH");
        process::exit(1);
    }

    if let Some(ref log_path) = log_file {
        let session_start = format!(
            "\n=== Import session started at {} ===\n",
            Utc::now().to_rfc3339()
        );
        let _ = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(log_path)
            .and_then(|mut file| file.write_all(session_start.as_bytes()));
    }

    let journal_root = zim_dir.join("Journal");
    let raw_store = zim_dir.join("raw_ai_notes");

    let temp_dir = if !dry_run {
        Some(TempDir::new()?)
    } else {
        None
    };

    if let Some(ref temp) = temp_dir {
        println!("Using temporary directory: {:?}", temp.path());
    }

    println!("Notable directory: {:?}", notable_dir);
    println!("Zim directory: {:?}", zim_dir);
    println!("Raw AI notes will be stored in: {:?}", raw_store);
    println!("Journal links will be added to: {:?}", journal_root);

    if dry_run {
        println!("\n[DRY RUN MODE] - No files will be modified");
    }

    if !dry_run {
        ensure_dir(&raw_store)?;
        ensure_dir(&journal_root)?;
        
        let raw_root_page = zim_dir.join("raw_ai_notes.txt");
        if !raw_root_page.exists() {
            fs::write(&raw_root_page, zim_header("Raw AI Notes"))?;
            println!("Created Zim root page: {:?}", raw_root_page);
        }
    }

    let mut md_files: Vec<PathBuf> = fs::read_dir(&notable_dir)?
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            if path.extension()? == "md" {
                Some(path)
            } else {
                None
            }
        })
        .collect();

    if md_files.is_empty() {
        logger.warning(&format!("No .md files found in {:?}", notable_dir));
        return Ok(());
    }

    // Sort files by creation date
    md_files.sort_by_key(|md_file| {
        let content = fs::read_to_string(md_file).unwrap_or_default();
        let (_, metadata) = parse_yaml_front_matter(&content).unwrap_or((String::new(), NotableMetadata {
            title: None,
            tags: None,
            created: None,
            modified: None,
        }));
        get_file_date(md_file, &metadata, "created", &logger)
    });

    println!("\nFound {} markdown files to process", md_files.len());

    let mut success_count = 0;
    let mut skip_count = 0;
    let mut error_count = 0;
    let mut used_slugs = HashSet::new();

    for (i, md_file) in md_files.iter().enumerate() {
        println!("\n[{}/{}] Processing: {}", 
            i + 1, 
            md_files.len(), 
            md_file.file_name().unwrap().to_string_lossy()
        );

        if dry_run {
            let content = fs::read_to_string(md_file).unwrap_or_default();
            let (_, metadata) = parse_yaml_front_matter(&content).unwrap_or((String::new(), NotableMetadata {
                title: None,
                tags: None,
                created: None,
                modified: None,
            }));
            let title = metadata.title
                .as_ref()
                .map(|s| s.as_str())
                .unwrap_or_else(|| md_file.file_stem().unwrap().to_str().unwrap());
            
            let slug = slugify(title, &raw_store, &mut used_slugs);
            let note_file = raw_store.join(format!("{}.txt", slug));
            let is_new_file = !note_file.exists();
            let needs_reimport = needs_update(md_file, &note_file, &metadata, &logger);
            
            let date_type = if is_new_file { "created" } else { "modified" };
            let journal_ts = get_file_date(md_file, &metadata, date_type, &logger);
            let local_ts = utc_to_local(journal_ts);
            let journal_page = journal_root
                .join(local_ts.format("%Y").to_string())
                .join(local_ts.format("%m").to_string())
                .join(format!("{}.txt", local_ts.format("%d")));

            if note_file.exists() && !needs_reimport {
                println!("  Would skip (already exists and up-to-date): {}", 
                    note_file.file_name().unwrap().to_string_lossy());
                skip_count += 1;
            } else {
                println!("  Would import as: {}", 
                    note_file.file_name().unwrap().to_string_lossy());
                println!("  Would add journal link to: {:?}", journal_page);
                success_count += 1;
            }
        } else {
            let result = import_md_file(
                md_file,
                &raw_store,
                &journal_root,
                temp_dir.as_ref().unwrap(),
                &mut used_slugs,
                &logger,
            );

            match result {
                ImportStatus::Success => success_count += 1,
                ImportStatus::Skipped => skip_count += 1,
                ImportStatus::Error => error_count += 1,
            }
        }
    }

    println!("\n{}", "=".repeat(50));
    println!("IMPORT SUMMARY");
    println!("{}", "=".repeat(50));
    println!("Total files processed: {}", md_files.len());
    println!("Successfully imported: {}", success_count);
    println!("Skipped (already exist): {}", skip_count);
    println!("Errors: {}", error_count);

    if let Some(ref log_path) = log_file {
        if !dry_run {
            let summary = format!(
                "\n=== Import session completed at {} ===\n\
                 Total: {}, Success: {}, Skipped: {}, Errors: {}\n",
                Utc::now().to_rfc3339(),
                md_files.len(),
                success_count,
                skip_count,
                error_count
            );
            
            let _ = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(log_path)
                .and_then(|mut file| file.write_all(summary.as_bytes()));
            
            println!("\nDetailed log written to: {:?}", log_path);
        }
    }

    Ok(())
}
