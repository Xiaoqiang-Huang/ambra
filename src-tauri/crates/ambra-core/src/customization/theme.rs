//! Custom UI theme packs (`<data_dir>/themes/<id>/theme.json`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::css::{sanitize_theme_css, MAX_THEME_CSS_BYTES};
use super::{
    contains_rel, ext_of, install_scanned, io_err, pack_err, path_string, read_json_manifest,
    remove_pack_dir, require_pack_id, scan_source_dir, unique_id_from_name,
    validate_relative_asset, validate_text_field, write_json_pretty,
};
use crate::AmbraError;

pub const THEME_MANIFEST: &str = "theme.json";
pub const THEME_SCHEMA: u32 = 1;
pub const THEME_MAX_BYTES: u64 = 30 * 1024 * 1024;
pub const THEME_ALLOWED_EXT: &[&str] = &[
    "json", "css", "png", "jpg", "jpeg", "webp", "gif", "svg", "md", "txt",
];
const THEME_IMAGE_EXT: &[&str] = &["png", "jpg", "jpeg", "webp", "gif", "svg"];
/// Token keys must target Ambra's design tokens (`--lg-*`) or the reserved `--ambra-*` namespace.
pub const THEME_TOKEN_PREFIXES: &[&str] = &["--lg-", "--ambra-"];
const MAX_TOKENS: usize = 200;

const TEMPLATE_THEME_JSON: &str =
    include_str!("../../../../../docs/customization/examples/theme-example/theme.json");
const TEMPLATE_THEME_CSS: &str =
    include_str!("../../../../../docs/customization/examples/theme-example/theme.css");
const TEMPLATE_THEME_README: &str =
    include_str!("../../../../../docs/customization/examples/theme-example/README.md");

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum ThemeBase {
    #[default]
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum BackgroundFit {
    #[default]
    Cover,
    Contain,
}

fn default_opacity() -> f64 {
    1.0
}

fn default_version() -> String {
    "1.0.0".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ThemeBackground {
    pub image: String,
    #[serde(default = "default_opacity")]
    pub opacity: f64,
    #[serde(default)]
    pub blur: f64,
    #[serde(default)]
    pub fit: BackgroundFit,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ThemeManifest {
    pub schema: u32,
    #[serde(default)]
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub author: String,
    #[serde(default = "default_version")]
    pub version: String,
    #[serde(default)]
    pub base: ThemeBase,
    #[serde(default)]
    pub tokens: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<ThemeBackground>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub css: Option<String>,
}

/// Installed theme as returned to the frontend.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct ThemePackDto {
    pub manifest: ThemeManifest,
    /// Absolute folder of the installed pack.
    pub dir: String,
    /// Absolute path of the background image, if any.
    pub background_path: Option<String>,
}

pub fn validate_theme_token(key: &str, value: &str) -> Result<(), AmbraError> {
    let key_ok = THEME_TOKEN_PREFIXES.iter().any(|p| key.starts_with(p))
        && key.len() <= 64
        && key[2..]
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-');
    if !key_ok {
        return Err(pack_err(format!(
            "Theme token '{key}' must start with --lg- or --ambra- and use [a-z0-9-]"
        )));
    }
    let lower = value.to_ascii_lowercase();
    let value_ok = !value.trim().is_empty()
        && value.len() <= 512
        && !value
            .chars()
            .any(|c| matches!(c, ';' | '{' | '}' | '<' | '>' | '\\') || c.is_control())
        && !lower.contains("url(")
        && !lower.contains("image-set(")
        && !lower.contains("expression(")
        && !lower.contains("javascript:")
        && !lower.contains('@');
    if !value_ok {
        return Err(pack_err(format!(
            "Theme token '{key}' has an unsafe value (no ; {{ }} < > \\ url() or @ allowed)"
        )));
    }
    Ok(())
}

pub fn validate_theme_manifest(m: &ThemeManifest) -> Result<(), AmbraError> {
    if m.schema != THEME_SCHEMA {
        return Err(pack_err(format!(
            "Unsupported theme schema {} (expected {THEME_SCHEMA})",
            m.schema
        )));
    }
    require_pack_id(&m.id)?;
    validate_text_field("Theme name", &m.name, 60, true)?;
    validate_text_field("Theme author", &m.author, 60, false)?;
    validate_text_field("Theme version", &m.version, 20, false)?;
    if m.tokens.len() > MAX_TOKENS {
        return Err(pack_err(format!(
            "A theme may define at most {MAX_TOKENS} tokens"
        )));
    }
    for (k, v) in &m.tokens {
        validate_theme_token(k, v)?;
    }
    if let Some(bg) = &m.background {
        validate_relative_asset(&bg.image, THEME_IMAGE_EXT)?;
        if !(0.0..=1.0).contains(&bg.opacity) {
            return Err(pack_err("background.opacity must be within 0..=1"));
        }
        if !(0.0..=40.0).contains(&bg.blur) {
            return Err(pack_err("background.blur must be within 0..=40"));
        }
    }
    if let Some(css) = &m.css {
        validate_relative_asset(css, &["css"])?;
    }
    Ok(())
}

fn to_dto(dir: &Path, manifest: ThemeManifest) -> ThemePackDto {
    let background_path = manifest
        .background
        .as_ref()
        .map(|bg| path_string(&dir.join(&bg.image)));
    ThemePackDto {
        manifest,
        dir: path_string(dir),
        background_path,
    }
}

fn load_installed(root: &Path, id: &str) -> Result<ThemePackDto, AmbraError> {
    require_pack_id(id)?;
    let dir = root.join(id);
    let manifest: ThemeManifest = read_json_manifest(&dir.join(THEME_MANIFEST))?;
    validate_theme_manifest(&manifest)?;
    if manifest.id != id {
        return Err(pack_err(format!(
            "Theme folder '{id}' does not match manifest id '{}'",
            manifest.id
        )));
    }
    Ok(to_dto(&dir, manifest))
}

/// Lists valid installed themes sorted by name (invalid folders are skipped).
pub fn list_themes(root: &Path) -> Result<Vec<ThemePackDto>, AmbraError> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(root) else {
        return Ok(out);
    };
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            if let Ok(dto) = load_installed(root, &name) {
                out.push(dto);
            }
        }
    }
    out.sort_by(|a, b| a.manifest.name.cmp(&b.manifest.name));
    Ok(out)
}

/// Validates a theme folder authored by the user and copies it into `root`.
pub fn install_theme_from_dir(root: &Path, src: &Path) -> Result<ThemePackDto, AmbraError> {
    let files = scan_source_dir(src, THEME_ALLOWED_EXT, THEME_MAX_BYTES)?;
    let manifest: ThemeManifest = read_json_manifest(&src.join(THEME_MANIFEST))?;
    validate_theme_manifest(&manifest)?;
    if let Some(bg) = &manifest.background {
        if !contains_rel(&files, Path::new(&bg.image)) {
            return Err(pack_err(format!(
                "Background image '{}' is missing",
                bg.image
            )));
        }
    }
    if let Some(css) = &manifest.css {
        if !contains_rel(&files, Path::new(css)) {
            return Err(pack_err(format!("Stylesheet '{css}' is missing")));
        }
    }
    let dir = install_scanned(src, &files, root, &manifest.id)?;
    Ok(to_dto(&dir, manifest))
}

/// Saves a theme from the in-app designer (creates or updates `<root>/<id>`).
pub fn save_theme(
    root: &Path,
    mut manifest: ThemeManifest,
    css: Option<&str>,
    background_src: Option<&Path>,
) -> Result<ThemePackDto, AmbraError> {
    manifest.schema = THEME_SCHEMA;
    if manifest.id.trim().is_empty() {
        manifest.id = unique_id_from_name(root, &manifest.name, "theme");
    }
    if manifest.version.trim().is_empty() {
        manifest.version = default_version();
    }
    require_pack_id(&manifest.id)?;
    let mut pre = manifest.clone();
    pre.background = None;
    pre.css = None;
    validate_theme_manifest(&pre)?;
    let dir = root.join(&manifest.id);
    std::fs::create_dir_all(&dir).map_err(|e| io_err("Cannot create theme folder", e))?;

    if let Some(src) = background_src {
        let meta = std::fs::symlink_metadata(src)
            .map_err(|e| io_err("Cannot read background image", e))?;
        let ext = ext_of(src).unwrap_or_default();
        if meta.file_type().is_symlink()
            || !meta.is_file()
            || !THEME_IMAGE_EXT.contains(&ext.as_str())
        {
            return Err(pack_err(
                "Background must be a png/jpg/jpeg/webp/gif/svg file",
            ));
        }
        if meta.len() > THEME_MAX_BYTES {
            return Err(pack_err("Background image exceeds 30 MB"));
        }
        let file_name = format!("background.{ext}");
        for old in THEME_IMAGE_EXT {
            let _ = std::fs::remove_file(dir.join(format!("background.{old}")));
        }
        std::fs::copy(src, dir.join(&file_name))
            .map_err(|e| io_err("Cannot copy background image", e))?;
        let mut bg = manifest.background.take().unwrap_or(ThemeBackground {
            image: String::new(),
            opacity: default_opacity(),
            blur: 0.0,
            fit: BackgroundFit::Cover,
        });
        bg.image = file_name;
        manifest.background = Some(bg);
    }
    if let Some(bg) = &manifest.background {
        if !dir.join(&bg.image).is_file() {
            return Err(pack_err(format!(
                "Background image '{}' is missing",
                bg.image
            )));
        }
    }

    match css.map(str::trim).filter(|c| !c.is_empty()) {
        Some(text) => {
            if text.len() > MAX_THEME_CSS_BYTES {
                return Err(pack_err("Theme CSS exceeds 256 KB"));
            }
            std::fs::write(dir.join("theme.css"), text)
                .map_err(|e| io_err("Cannot write CSS", e))?;
            manifest.css = Some("theme.css".to_string());
        }
        None => {
            let _ = std::fs::remove_file(dir.join("theme.css"));
            manifest.css = None;
        }
    }

    validate_theme_manifest(&manifest)?;
    write_json_pretty(&dir.join(THEME_MANIFEST), &manifest)?;
    Ok(to_dto(&dir, manifest))
}

pub fn delete_theme(root: &Path, id: &str) -> Result<(), AmbraError> {
    remove_pack_dir(root, id)
}

/// Returns the sanitized stylesheet of an installed theme (empty if it has none).
pub fn read_theme_css(root: &Path, id: &str) -> Result<String, AmbraError> {
    let dto = load_installed(root, id)?;
    let Some(rel) = dto.manifest.css.as_ref() else {
        return Ok(String::new());
    };
    let path = PathBuf::from(&dto.dir).join(rel);
    let meta = std::fs::symlink_metadata(&path).map_err(|e| io_err("Cannot read theme CSS", e))?;
    if meta.file_type().is_symlink() || meta.len() > (MAX_THEME_CSS_BYTES as u64) * 2 {
        return Err(pack_err("Theme CSS is too large or not a regular file"));
    }
    let raw = std::fs::read_to_string(&path).map_err(|e| io_err("Cannot read theme CSS", e))?;
    Ok(sanitize_theme_css(&raw))
}

/// Writes an editable example theme folder and returns its path.
pub fn write_theme_template(templates_root: &Path) -> Result<PathBuf, AmbraError> {
    let dir = templates_root.join("theme-example");
    std::fs::create_dir_all(&dir).map_err(|e| io_err("Cannot create template folder", e))?;
    for (name, body) in [
        (THEME_MANIFEST, TEMPLATE_THEME_JSON),
        ("theme.css", TEMPLATE_THEME_CSS),
        ("README.md", TEMPLATE_THEME_README),
    ] {
        std::fs::write(dir.join(name), body).map_err(|e| io_err("Cannot write template", e))?;
    }
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn manifest(id: &str) -> ThemeManifest {
        let mut tokens = BTreeMap::new();
        tokens.insert("--lg-accent".to_string(), "#3366ff".to_string());
        ThemeManifest {
            schema: 1,
            id: id.to_string(),
            name: "Ocean".to_string(),
            author: "me".to_string(),
            version: "1.0.0".to_string(),
            base: ThemeBase::Dark,
            tokens,
            background: None,
            css: None,
        }
    }

    #[test]
    fn token_validation() {
        assert!(validate_theme_token("--lg-accent", "#fff").is_ok());
        assert!(validate_theme_token("--ambra-glow", "0 0 4px rgba(0,0,0,.2)").is_ok());
        assert!(validate_theme_token("--other", "#fff").is_err());
        assert!(validate_theme_token("--lg-Accent", "#fff").is_err());
        assert!(validate_theme_token("--lg-a", "red; } body {").is_err());
        assert!(validate_theme_token("--lg-a", "url(https://x)").is_err());
        assert!(validate_theme_token("--lg-a", "<script>").is_err());
        assert!(validate_theme_token("--lg-a", " ").is_err());
    }

    #[test]
    fn template_is_a_valid_theme() {
        let tmp = tempdir().unwrap();
        let tpl = write_theme_template(&tmp.path().join("templates")).unwrap();
        let root = tmp.path().join("themes");
        let dto = install_theme_from_dir(&root, &tpl).unwrap();
        assert_eq!(list_themes(&root).unwrap().len(), 1);
        assert!(!read_theme_css(&root, &dto.manifest.id).unwrap().is_empty());
    }

    #[test]
    fn install_rejects_missing_assets_and_bad_manifest() {
        let tmp = tempdir().unwrap();
        let src = tmp.path().join("src");
        std::fs::create_dir_all(&src).unwrap();
        let mut m = manifest("ocean");
        m.background = Some(ThemeBackground {
            image: "bg.png".into(),
            opacity: 0.5,
            blur: 4.0,
            fit: BackgroundFit::Cover,
        });
        write_json_pretty(&src.join(THEME_MANIFEST), &m).unwrap();
        let root = tmp.path().join("themes");
        assert!(install_theme_from_dir(&root, &src).is_err());
        std::fs::write(src.join("bg.png"), [1u8; 8]).unwrap();
        let dto = install_theme_from_dir(&root, &src).unwrap();
        assert!(dto.background_path.unwrap().ends_with("bg.png"));

        m.id = "../escape".into();
        write_json_pretty(&src.join(THEME_MANIFEST), &m).unwrap();
        assert!(install_theme_from_dir(&root, &src).is_err());
        std::fs::write(src.join(THEME_MANIFEST), "{not json").unwrap();
        assert!(install_theme_from_dir(&root, &src).is_err());
    }

    #[test]
    fn save_update_and_delete_theme() {
        let tmp = tempdir().unwrap();
        let root = tmp.path().join("themes");
        let bg = tmp.path().join("pic.jpg");
        std::fs::write(&bg, [1u8; 8]).unwrap();
        let mut m = manifest("");
        m.background = Some(ThemeBackground {
            image: "placeholder.png".into(),
            opacity: 0.4,
            blur: 2.0,
            fit: BackgroundFit::Contain,
        });
        let dto = save_theme(&root, m, Some(".x { color: red; }"), Some(&bg)).unwrap();
        assert_eq!(dto.manifest.id, "ocean");
        assert_eq!(
            dto.manifest.background.as_ref().unwrap().image,
            "background.jpg"
        );
        assert_eq!(dto.manifest.css.as_deref(), Some("theme.css"));

        // Update without new background keeps the existing file and drops CSS.
        let updated = save_theme(&root, dto.manifest.clone(), None, None).unwrap();
        assert!(updated.manifest.css.is_none());
        assert_eq!(read_theme_css(&root, "ocean").unwrap(), "");

        let mut bad = dto.manifest.clone();
        bad.tokens.insert("--lg-x".into(), "a;b".into());
        assert!(save_theme(&root, bad, None, None).is_err());

        delete_theme(&root, "ocean").unwrap();
        assert!(list_themes(&root).unwrap().is_empty());
        assert!(delete_theme(&root, "ocean").is_err());
    }

    #[test]
    fn manifest_range_checks() {
        let mut m = manifest("ok-id");
        m.schema = 2;
        assert!(validate_theme_manifest(&m).is_err());
        let mut m = manifest("ok-id");
        m.background = Some(ThemeBackground {
            image: "bg.png".into(),
            opacity: 1.5,
            blur: 0.0,
            fit: BackgroundFit::Cover,
        });
        assert!(validate_theme_manifest(&m).is_err());
        let mut m = manifest("ok-id");
        m.css = Some("../x.css".into());
        assert!(validate_theme_manifest(&m).is_err());
        let mut m = manifest("ok-id");
        m.name = String::new();
        assert!(validate_theme_manifest(&m).is_err());
    }
}
