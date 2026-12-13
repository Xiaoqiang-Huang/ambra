//! Custom desktop-pet character packs (`<data_dir>/pets/<id>/pet.json`).

use std::collections::BTreeMap;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use zip::ZipArchive;

use super::{
    contains_rel, ext_of, install_scanned, io_err, is_valid_pack_id, pack_err, path_string,
    read_json_manifest, remove_pack_dir, require_pack_id, scan_source_dir, unique_id_from_name,
    validate_relative_asset, validate_text_field, write_json_pretty, MAX_PACK_FILES,
};
use crate::AmbraError;

pub const PET_MANIFEST: &str = "pet.json";
pub const PET_SCHEMA: u32 = 1;
pub const PET_MAX_BYTES: u64 = 60 * 1024 * 1024;
/// Emotion keys understood by the desktop pet (mirrors `PetEmotion` in the frontend).
pub const PET_EMOTIONS: &[&str] = &[
    "idle", "happy", "thinking", "working", "shy", "focus", "sleepy",
];
pub const PET_IMAGE_EXT: &[&str] = &["png", "jpg", "jpeg", "webp", "gif", "apng"];
pub const PET_AUDIO_EXT: &[&str] = &["mp3", "wav", "ogg"];
/// Images + audio + Live2D runtime files (`.moc3`, `.model3.json`, `.motion3.json`, `.exp3.json`,
/// `.physics3.json` are all covered by `moc3`/`json`; `moc`/`mtn` cover Cubism 2 models).
pub const PET_ALLOWED_EXT: &[&str] = &[
    "json", "png", "jpg", "jpeg", "webp", "gif", "apng", "mp3", "wav", "ogg", "moc3", "moc", "mtn",
    "md", "txt",
];
const MAX_LINES_PER_KIND: usize = 50;

const TEMPLATE_PET_JSON: &str =
    include_str!("../../../../../docs/customization/examples/pet-example/pet.json");
const TEMPLATE_PET_README: &str =
    include_str!("../../../../../docs/customization/examples/pet-example/README.md");

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum PetRenderer {
    #[default]
    Sprite,
    Spritesheet,
    Live2d,
}

fn default_sprite_size() -> u32 {
    180
}

fn default_sheet_cols() -> u32 {
    8
}

fn default_sheet_rows() -> u32 {
    9
}

fn default_sheet_frame_width() -> u32 {
    192
}

fn default_sheet_frame_height() -> u32 {
    208
}

fn default_sheet_fps() -> u32 {
    8
}

fn default_scale() -> f64 {
    1.0
}

fn default_version() -> String {
    "1.0.0".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PetSpriteSpec {
    pub states: BTreeMap<String, String>,
    #[serde(default = "default_sprite_size")]
    pub width: u32,
    #[serde(default = "default_sprite_size")]
    pub height: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PetSpriteSheetRow {
    pub row: u32,
    pub frames: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PetSpriteSheetSpec {
    pub image: String,
    #[serde(default = "default_sheet_cols")]
    pub cols: u32,
    #[serde(default = "default_sheet_rows")]
    pub rows: u32,
    #[serde(default = "default_sheet_frame_width")]
    pub frame_width: u32,
    #[serde(default = "default_sheet_frame_height")]
    pub frame_height: u32,
    #[serde(default = "default_sheet_fps")]
    pub fps: u32,
    pub states: BTreeMap<String, PetSpriteSheetRow>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound: Option<String>,
    #[serde(default)]
    pub pixelated: bool,
}

/// Default emotion-to-row mapping for standard Codex / DSH `8x9` (`192x208`) sprite sheets.
/// Frame counts match the populated cells of each row so trailing transparent cells never flash.
fn codex_default_sheet_states() -> BTreeMap<String, PetSpriteSheetRow> {
    BTreeMap::from([
        ("idle".into(), PetSpriteSheetRow { row: 0, frames: 6 }),
        ("focus".into(), PetSpriteSheetRow { row: 1, frames: 8 }),
        ("shy".into(), PetSpriteSheetRow { row: 3, frames: 4 }),
        ("happy".into(), PetSpriteSheetRow { row: 4, frames: 5 }),
        ("sleepy".into(), PetSpriteSheetRow { row: 6, frames: 6 }),
        ("working".into(), PetSpriteSheetRow { row: 7, frames: 6 }),
        ("thinking".into(), PetSpriteSheetRow { row: 8, frames: 6 }),
    ])
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PetLive2dSpec {
    pub model: String,
    #[serde(default = "default_scale")]
    pub scale: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct PetEffects {
    pub hologram: bool,
    pub float: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct PetLines {
    pub greeting: Vec<String>,
    pub idle: Vec<String>,
    pub pat: Vec<String>,
    pub poke: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PetManifest {
    pub schema: u32,
    #[serde(default)]
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub author: String,
    #[serde(default = "default_version")]
    pub version: String,
    #[serde(default)]
    pub renderer: PetRenderer,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sprite: Option<PetSpriteSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spritesheet: Option<PetSpriteSheetSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub live2d: Option<PetLive2dSpec>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub effects: Option<PetEffects>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lines: Option<PetLines>,
}

/// Installed character as returned to the frontend.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct PetPackDto {
    pub manifest: PetManifest,
    pub dir: String,
    /// Absolute image path per emotion (sprite renderer only).
    pub state_paths: BTreeMap<String, String>,
    /// Absolute sprite-sheet image path (spritesheet renderer only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spritesheet_path: Option<String>,
    /// Optional absolute sound file path (spritesheet renderer only).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sound_path: Option<String>,
    /// Absolute Live2D model json path (live2d renderer only).
    pub model_path: Option<String>,
}

/// Payload of the in-app character creator.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase", default)]
pub struct PetCreateRequest {
    pub name: String,
    pub author: String,
    /// emotion -> absolute source image path chosen by the user
    pub states: BTreeMap<String, String>,
    pub effects: PetEffects,
    pub lines: PetLines,
}

fn validate_lines(lines: &PetLines) -> Result<(), AmbraError> {
    for (kind, list) in [
        ("greeting", &lines.greeting),
        ("idle", &lines.idle),
        ("pat", &lines.pat),
        ("poke", &lines.poke),
    ] {
        if list.len() > MAX_LINES_PER_KIND {
            return Err(pack_err(format!(
                "lines.{kind} may contain at most {MAX_LINES_PER_KIND} entries"
            )));
        }
        for line in list {
            validate_text_field(&format!("lines.{kind} entry"), line, 200, true)?;
        }
    }
    Ok(())
}

pub fn validate_pet_manifest(m: &PetManifest) -> Result<(), AmbraError> {
    if m.schema != PET_SCHEMA {
        return Err(pack_err(format!(
            "Unsupported pet schema {} (expected {PET_SCHEMA})",
            m.schema
        )));
    }
    require_pack_id(&m.id)?;
    validate_text_field("Character name", &m.name, 40, true)?;
    validate_text_field("Character author", &m.author, 60, false)?;
    validate_text_field("Character version", &m.version, 20, false)?;
    match m.renderer {
        PetRenderer::Sprite => {
            let sprite = m
                .sprite
                .as_ref()
                .ok_or_else(|| pack_err("Sprite characters require a 'sprite' section"))?;
            if !sprite.states.contains_key("idle") {
                return Err(pack_err("sprite.states.idle is required"));
            }
            for (emotion, rel) in &sprite.states {
                if !PET_EMOTIONS.contains(&emotion.as_str()) {
                    return Err(pack_err(format!(
                        "Unknown emotion '{emotion}' (allowed: {})",
                        PET_EMOTIONS.join(", ")
                    )));
                }
                validate_relative_asset(rel, PET_IMAGE_EXT)?;
            }
            if !(32..=1024).contains(&sprite.width) || !(32..=1024).contains(&sprite.height) {
                return Err(pack_err("sprite.width/height must be within 32..=1024"));
            }
        }
        PetRenderer::Spritesheet => {
            let sheet = m.spritesheet.as_ref().ok_or_else(|| {
                pack_err("Spritesheet characters require a 'spritesheet' section")
            })?;
            validate_relative_asset(&sheet.image, PET_IMAGE_EXT)?;
            if let Some(sound) = &sheet.sound {
                validate_relative_asset(sound, PET_AUDIO_EXT)?;
            }
            if !(1..=32).contains(&sheet.cols) || !(1..=32).contains(&sheet.rows) {
                return Err(pack_err("spritesheet.cols/rows must be within 1..=32"));
            }
            if !(16..=1024).contains(&sheet.frame_width)
                || !(16..=1024).contains(&sheet.frame_height)
            {
                return Err(pack_err(
                    "spritesheet.frameWidth/frameHeight must be within 16..=1024",
                ));
            }
            if !(1..=30).contains(&sheet.fps) {
                return Err(pack_err("spritesheet.fps must be within 1..=30"));
            }
            if !sheet.states.contains_key("idle") {
                return Err(pack_err("spritesheet.states.idle is required"));
            }
            for (emotion, row_spec) in &sheet.states {
                if !PET_EMOTIONS.contains(&emotion.as_str()) {
                    return Err(pack_err(format!(
                        "Unknown emotion '{emotion}' (allowed: {})",
                        PET_EMOTIONS.join(", ")
                    )));
                }
                if row_spec.row >= sheet.rows {
                    return Err(pack_err(format!(
                        "spritesheet.states.{emotion}.row ({}) must be < rows ({})",
                        row_spec.row, sheet.rows
                    )));
                }
                if row_spec.frames == 0 || row_spec.frames > sheet.cols {
                    return Err(pack_err(format!(
                        "spritesheet.states.{emotion}.frames ({}) must be within 1..={}",
                        row_spec.frames, sheet.cols
                    )));
                }
            }
        }
        PetRenderer::Live2d => {
            let l2d = m
                .live2d
                .as_ref()
                .ok_or_else(|| pack_err("Live2D characters require a 'live2d' section"))?;
            validate_relative_asset(&l2d.model, &["json"])?;
            let lower = l2d.model.to_ascii_lowercase();
            if !(lower.ends_with(".model3.json") || lower.ends_with(".model.json")) {
                return Err(pack_err(
                    "live2d.model must point to a .model3.json or .model.json file",
                ));
            }
            if !(0.01..=10.0).contains(&l2d.scale) {
                return Err(pack_err("live2d.scale must be within 0.01..=10"));
            }
        }
    }
    if let Some(lines) = &m.lines {
        validate_lines(lines)?;
    }
    Ok(())
}

fn referenced_assets(m: &PetManifest) -> Vec<String> {
    match m.renderer {
        PetRenderer::Sprite => m
            .sprite
            .as_ref()
            .map(|s| s.states.values().cloned().collect())
            .unwrap_or_default(),
        PetRenderer::Spritesheet => m
            .spritesheet
            .as_ref()
            .map(|s| {
                let mut out = vec![s.image.clone()];
                if let Some(sound) = &s.sound {
                    out.push(sound.clone());
                }
                out
            })
            .unwrap_or_default(),
        PetRenderer::Live2d => m
            .live2d
            .as_ref()
            .map(|l| vec![l.model.clone()])
            .unwrap_or_default(),
    }
}

fn to_dto(dir: &Path, manifest: PetManifest) -> PetPackDto {
    let state_paths = manifest
        .sprite
        .as_ref()
        .filter(|_| manifest.renderer == PetRenderer::Sprite)
        .map(|s| {
            s.states
                .iter()
                .map(|(k, v)| (k.clone(), path_string(&dir.join(v))))
                .collect()
        })
        .unwrap_or_default();
    let spritesheet_path = manifest
        .spritesheet
        .as_ref()
        .filter(|_| manifest.renderer == PetRenderer::Spritesheet)
        .map(|s| path_string(&dir.join(&s.image)));
    let sound_path = manifest
        .spritesheet
        .as_ref()
        .filter(|_| manifest.renderer == PetRenderer::Spritesheet)
        .and_then(|s| s.sound.as_ref())
        .map(|snd| path_string(&dir.join(snd)));
    let model_path = manifest
        .live2d
        .as_ref()
        .filter(|_| manifest.renderer == PetRenderer::Live2d)
        .map(|l| path_string(&dir.join(&l.model)));
    PetPackDto {
        manifest,
        dir: path_string(dir),
        state_paths,
        spritesheet_path,
        sound_path,
        model_path,
    }
}

fn load_installed(root: &Path, id: &str) -> Result<PetPackDto, AmbraError> {
    require_pack_id(id)?;
    let dir = root.join(id);
    let manifest: PetManifest = read_json_manifest(&dir.join(PET_MANIFEST))?;
    validate_pet_manifest(&manifest)?;
    if manifest.id != id {
        return Err(pack_err(format!(
            "Character folder '{id}' does not match manifest id '{}'",
            manifest.id
        )));
    }
    Ok(to_dto(&dir, manifest))
}

/// Lists valid installed characters sorted by name (invalid folders are skipped).
pub fn list_pets(root: &Path) -> Result<Vec<PetPackDto>, AmbraError> {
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

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CodexPetJson {
    id: Option<String>,
    display_name: Option<String>,
    name: Option<String>,
    spritesheet_path: Option<String>,
}

#[derive(Debug)]
struct DetectedCommunitySheet {
    preferred_id: Option<String>,
    display_name: String,
    author: String,
    sheet_abs: PathBuf,
    sound_abs: Option<PathBuf>,
}

fn is_regular_file_with_ext(path: &Path, allowed_ext: &[&str]) -> Result<u64, AmbraError> {
    let meta = std::fs::symlink_metadata(path)
        .map_err(|e| io_err(&format!("Cannot read '{}'", path.display()), e))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(pack_err(format!(
            "Asset '{}' must be a regular file (symlinks are not allowed)",
            path.display()
        )));
    }
    let ext = ext_of(path).unwrap_or_default();
    if !allowed_ext.contains(&ext.as_str()) {
        return Err(pack_err(format!(
            "Asset '{}' has an unsupported extension",
            path.display()
        )));
    }
    Ok(meta.len())
}

fn find_first_audio_in(dirs: &[PathBuf]) -> Option<PathBuf> {
    for dir in dirs {
        for stem in ["voice", "sound", "complete", "sfx"] {
            for ext in PET_AUDIO_EXT {
                let candidate = dir.join(format!("{stem}.{ext}"));
                if std::fs::symlink_metadata(&candidate)
                    .map(|m| m.is_file() && !m.file_type().is_symlink())
                    .unwrap_or(false)
                {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

fn parse_codex_pet_dir(
    dir: &Path,
    fallback_audio_root: &Path,
) -> Result<Option<DetectedCommunitySheet>, AmbraError> {
    let manifest_path = dir.join(PET_MANIFEST);
    let Ok(meta) = std::fs::symlink_metadata(&manifest_path) else {
        return Ok(None);
    };
    if meta.file_type().is_symlink() || !meta.is_file() || meta.len() > 256 * 1024 {
        return Ok(None);
    }
    let Ok(raw) = std::fs::read_to_string(&manifest_path) else {
        return Ok(None);
    };
    let raw = raw.trim_start_matches('\u{feff}');
    let Ok(val) = serde_json::from_str::<serde_json::Value>(raw) else {
        return Ok(None);
    };
    // Ambra native packs always include "schema"; defer those to the standard validator.
    if val.get("schema").is_some() {
        return Ok(None);
    }
    let Ok(codex) = serde_json::from_value::<CodexPetJson>(val) else {
        return Ok(None);
    };
    let Some(rel_sheet) = codex.spritesheet_path else {
        return Ok(None);
    };
    let clean_rel = validate_relative_asset(&rel_sheet, PET_IMAGE_EXT)?;
    let sheet_abs = dir.join(&clean_rel);
    let display_name = codex
        .display_name
        .or(codex.name)
        .or_else(|| dir.file_name().map(|n| n.to_string_lossy().to_string()))
        .unwrap_or_else(|| "Codex Pet".to_string());
    let sound_abs = find_first_audio_in(&[
        dir.to_path_buf(),
        dir.join("assets"),
        fallback_audio_root.join("assets"),
    ]);
    Ok(Some(DetectedCommunitySheet {
        preferred_id: codex.id,
        display_name,
        author: "Codex Community".to_string(),
        sheet_abs,
        sound_abs,
    }))
}

fn detect_community_spritesheet(src: &Path) -> Result<Option<DetectedCommunitySheet>, AmbraError> {
    // 1. Direct Codex pet folder (e.g. `pets/tieshan-kun/` with Codex `pet.json` + `spritesheet.webp`)
    if let Some(found) = parse_codex_pet_dir(src, src)? {
        return Ok(Some(found));
    }
    // 2. Cloned Codex repo root containing `pets/<subid>/pet.json`
    let pets_sub = src.join("pets");
    if std::fs::symlink_metadata(&pets_sub)
        .map(|m| m.is_dir() && !m.file_type().is_symlink())
        .unwrap_or(false)
    {
        let mut subdirs: Vec<PathBuf> = std::fs::read_dir(&pets_sub)
            .ok()
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| {
                e.file_type()
                    .map(|t| t.is_dir() && !t.is_symlink())
                    .unwrap_or(false)
            })
            .map(|e| e.path())
            .collect();
        subdirs.sort();
        for sub in subdirs {
            if let Some(found) = parse_codex_pet_dir(&sub, src)? {
                return Ok(Some(found));
            }
        }
    }
    // 3. DSH / raw sprite-sheet folder (`spritesheet.webp` or `assets/spritesheet.webp`)
    for dir in [src.to_path_buf(), src.join("assets")] {
        for ext in ["webp", "png", "gif", "apng"] {
            let candidate = dir.join(format!("spritesheet.{ext}"));
            if std::fs::symlink_metadata(&candidate).is_ok() {
                let mut display_name = src
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .filter(|s| !s.is_empty())
                    .unwrap_or_else(|| "SpriteSheet Pet".to_string());
                let pkg_json = src.join("kunpet.package.json");
                if let Ok(raw) = std::fs::read_to_string(&pkg_json) {
                    if let Ok(val) = serde_json::from_str::<serde_json::Value>(
                        raw.trim_start_matches('\u{feff}'),
                    ) {
                        if let Some(n) = val.get("name").and_then(|v| v.as_str()) {
                            let trimmed = n.trim();
                            if !trimmed.is_empty() && trimmed.chars().count() <= 40 {
                                display_name = trimmed.to_string();
                            }
                        }
                    }
                }
                let sound_abs = find_first_audio_in(&[src.to_path_buf(), src.join("assets")]);
                return Ok(Some(DetectedCommunitySheet {
                    preferred_id: None,
                    display_name,
                    author: "Community Pack".to_string(),
                    sheet_abs: candidate,
                    sound_abs,
                }));
            }
        }
    }
    Ok(None)
}

fn install_detected_community_sheet(
    root: &Path,
    detected: DetectedCommunitySheet,
) -> Result<PetPackDto, AmbraError> {
    let mut total_bytes = is_regular_file_with_ext(&detected.sheet_abs, PET_IMAGE_EXT)?;
    let sheet_ext = ext_of(&detected.sheet_abs).unwrap_or_else(|| "webp".into());
    let sheet_rel = format!("spritesheet.{sheet_ext}");

    let sound_rel = if let Some(ref snd) = detected.sound_abs {
        total_bytes = total_bytes.saturating_add(is_regular_file_with_ext(snd, PET_AUDIO_EXT)?);
        let snd_ext = ext_of(snd).unwrap_or_else(|| "mp3".into());
        Some(format!("sound.{snd_ext}"))
    } else {
        None
    };

    if total_bytes > PET_MAX_BYTES {
        return Err(pack_err(format!(
            "Pack exceeds the size limit of {} MB",
            PET_MAX_BYTES / (1024 * 1024)
        )));
    }

    let id = match detected.preferred_id.as_deref().map(str::trim) {
        Some(pid) if is_valid_pack_id(pid) => pid.to_string(),
        _ => unique_id_from_name(root, &detected.display_name, "pet"),
    };
    let clean_name: String = detected
        .display_name
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(40)
        .collect();
    let display_name = if clean_name.is_empty() {
        id.clone()
    } else {
        clean_name
    };

    let manifest = PetManifest {
        schema: PET_SCHEMA,
        id: id.clone(),
        name: display_name,
        author: detected.author,
        version: default_version(),
        renderer: PetRenderer::Spritesheet,
        sprite: None,
        spritesheet: Some(PetSpriteSheetSpec {
            image: sheet_rel.clone(),
            cols: default_sheet_cols(),
            rows: default_sheet_rows(),
            frame_width: default_sheet_frame_width(),
            frame_height: default_sheet_frame_height(),
            fps: default_sheet_fps(),
            states: codex_default_sheet_states(),
            sound: sound_rel.clone(),
            pixelated: false,
        }),
        live2d: None,
        effects: Some(PetEffects {
            hologram: false,
            float: false,
        }),
        lines: None,
    };
    validate_pet_manifest(&manifest)?;

    std::fs::create_dir_all(root).map_err(|e| io_err("Cannot create pack root", e))?;
    let staging = root.join(format!(".staging-{id}-{}", ulid::Ulid::new()));
    std::fs::create_dir_all(&staging).map_err(|e| io_err("Cannot create staging folder", e))?;
    let result = (|| {
        std::fs::copy(&detected.sheet_abs, staging.join(&sheet_rel))
            .map_err(|e| io_err("Cannot copy spritesheet", e))?;
        if let (Some(snd_abs), Some(snd_rel)) = (&detected.sound_abs, &sound_rel) {
            std::fs::copy(snd_abs, staging.join(snd_rel))
                .map_err(|e| io_err("Cannot copy pet sound", e))?;
        }
        write_json_pretty(&staging.join(PET_MANIFEST), &manifest)?;
        let target = root.join(&id);
        if target.exists() {
            remove_pack_dir(root, &id)?;
        }
        std::fs::rename(&staging, &target).map_err(|e| io_err("Cannot finalize pack", e))?;
        Ok(target)
    })();
    if let Err(err) = result {
        let _ = std::fs::remove_dir_all(&staging);
        return Err(err);
    }
    let dir = result.unwrap();
    Ok(to_dto(&dir, manifest))
}

/// Payload for installing a downloaded single-file community sprite sheet directly.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteSpriteSheetInstall {
    pub preferred_id: Option<String>,
    pub name: String,
    pub author: String,
    pub sheet_bytes: Vec<u8>,
    pub sound_bytes: Option<(String, Vec<u8>)>,
}

struct TempDirGuard(PathBuf);

impl Drop for TempDirGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn detect_image_ext_from_bytes(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("webp");
    }
    if bytes.len() >= 8 && &bytes[0..8] == b"\x89PNG\r\n\x1a\n" {
        return Some("png");
    }
    if bytes.len() >= 6 && (&bytes[0..6] == b"GIF87a" || &bytes[0..6] == b"GIF89a") {
        return Some("gif");
    }
    None
}

/// Validates and installs a downloaded community `8x9` sprite-sheet pack from raw bytes.
pub fn install_pet_from_spritesheet_bytes(
    root: &Path,
    spec: &RemoteSpriteSheetInstall,
) -> Result<PetPackDto, AmbraError> {
    if spec.sheet_bytes.is_empty() {
        return Err(pack_err("Downloaded spritesheet is empty"));
    }
    let sound_len = spec
        .sound_bytes
        .as_ref()
        .map(|(_, b)| b.len() as u64)
        .unwrap_or(0);
    let total = (spec.sheet_bytes.len() as u64).saturating_add(sound_len);
    if total > PET_MAX_BYTES {
        return Err(pack_err(format!(
            "Pack exceeds the size limit of {} MB",
            PET_MAX_BYTES / (1024 * 1024)
        )));
    }
    let img_ext = detect_image_ext_from_bytes(&spec.sheet_bytes)
        .ok_or_else(|| pack_err("Downloaded spritesheet is not a valid WebP, PNG, or GIF image"))?;

    std::fs::create_dir_all(root).map_err(|e| io_err("Cannot create pack root", e))?;
    let temp = TempDirGuard(root.join(format!(".remote-{}", ulid::Ulid::new())));
    std::fs::create_dir_all(&temp.0).map_err(|e| io_err("Cannot create temp folder", e))?;
    let sheet_abs = temp.0.join(format!("spritesheet.{img_ext}"));
    std::fs::write(&sheet_abs, &spec.sheet_bytes)
        .map_err(|e| io_err("Cannot write spritesheet", e))?;

    let sound_abs = if let Some((ref ext, ref bytes)) = spec.sound_bytes {
        let lower = ext.to_ascii_lowercase();
        if !PET_AUDIO_EXT.contains(&lower.as_str()) {
            return Err(pack_err(format!("Unsupported audio extension '{ext}'")));
        }
        let p = temp.0.join(format!("voice.{lower}"));
        std::fs::write(&p, bytes).map_err(|e| io_err("Cannot write sound file", e))?;
        Some(p)
    } else {
        None
    };

    let clean_author: String = spec
        .author
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(60)
        .collect();
    let detected = DetectedCommunitySheet {
        preferred_id: spec.preferred_id.clone(),
        display_name: spec.name.clone(),
        author: if clean_author.is_empty() {
            "Community Pack".to_string()
        } else {
            clean_author
        },
        sheet_abs,
        sound_abs,
    };
    install_detected_community_sheet(root, detected)
}

fn is_zip_symlink(unix_mode: Option<u32>) -> bool {
    unix_mode
        .map(|mode| (mode & 0o170000) == 0o120000)
        .unwrap_or(false)
}

fn is_ignored_zip_path(rel: &Path) -> bool {
    rel.components().any(|c| {
        let s = c.as_os_str().to_string_lossy();
        s == "__MACOSX"
            || s.starts_with('.')
            || s.eq_ignore_ascii_case("thumbs.db")
            || s.eq_ignore_ascii_case("desktop.ini")
    })
}

fn unwrap_single_root_dir(dir: &Path) -> PathBuf {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return dir.to_path_buf();
    };
    let mut subdirs = Vec::new();
    let mut file_count = 0usize;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name.starts_with('.') || name == "__MACOSX" {
            continue;
        }
        match entry.file_type() {
            Ok(ft) if ft.is_dir() && !ft.is_symlink() => subdirs.push(entry.path()),
            Ok(ft) if ft.is_file() => file_count += 1,
            _ => {}
        }
    }
    if file_count == 0 && subdirs.len() == 1 {
        subdirs.remove(0)
    } else {
        dir.to_path_buf()
    }
}

fn extract_zip_safely<R: Read + std::io::Seek>(
    reader: R,
    dest_dir: &Path,
) -> Result<PathBuf, AmbraError> {
    let mut archive =
        ZipArchive::new(reader).map_err(|e| pack_err(format!("Invalid ZIP archive: {e}")))?;
    if archive.len() > MAX_PACK_FILES {
        return Err(pack_err(format!(
            "ZIP archive contains too many entries (limit: {MAX_PACK_FILES})"
        )));
    }

    let mut total_unpacked: u64 = 0;
    for i in 0..archive.len() {
        let entry = archive
            .by_index(i)
            .map_err(|e| pack_err(format!("Cannot read ZIP entry #{i}: {e}")))?;
        if is_zip_symlink(entry.unix_mode()) {
            return Err(pack_err("Symlinks are not allowed inside ZIP packs"));
        }
        let Some(rel) = entry.enclosed_name() else {
            return Err(pack_err(format!(
                "ZIP entry '{}' escapes archive root",
                entry.name()
            )));
        };
        if rel.as_os_str().is_empty() || is_ignored_zip_path(&rel) {
            continue;
        }
        let target = dest_dir.join(&rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&target)
                .map_err(|e| io_err("Cannot create directory from ZIP", e))?;
            continue;
        }
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)
                .map_err(|e| io_err("Cannot create parent folder from ZIP", e))?;
        }
        let remaining = PET_MAX_BYTES.saturating_sub(total_unpacked);
        let mut limited = entry.take(remaining.saturating_add(1));
        let mut out = std::fs::File::create(&target)
            .map_err(|e| io_err("Cannot create extracted file", e))?;
        let written = std::io::copy(&mut limited, &mut out)
            .map_err(|e| io_err("Cannot extract file from ZIP", e))?;
        total_unpacked = total_unpacked.saturating_add(written);
        if total_unpacked > PET_MAX_BYTES {
            return Err(pack_err(format!(
                "ZIP contents exceed the size limit of {} MB",
                PET_MAX_BYTES / (1024 * 1024)
            )));
        }
    }

    Ok(unwrap_single_root_dir(dest_dir))
}

/// Safely unpacks an in-memory `.zip` archive (supporting Ambra packs, Codex `8x9` zips,
/// GitHub "Download ZIP" archives, and DSH repos) and installs the detected character into `root`.
pub fn install_pet_from_zip_bytes(root: &Path, bytes: &[u8]) -> Result<PetPackDto, AmbraError> {
    if bytes.is_empty() {
        return Err(pack_err("ZIP archive is empty"));
    }
    if bytes.len() as u64 > PET_MAX_BYTES {
        return Err(pack_err(format!(
            "ZIP archive exceeds the size limit of {} MB",
            PET_MAX_BYTES / (1024 * 1024)
        )));
    }
    std::fs::create_dir_all(root).map_err(|e| io_err("Cannot create pack root", e))?;
    let temp = TempDirGuard(root.join(format!(".extract-{}", ulid::Ulid::new())));
    std::fs::create_dir_all(&temp.0).map_err(|e| io_err("Cannot create extraction folder", e))?;
    let effective_dir = extract_zip_safely(Cursor::new(bytes), &temp.0)?;
    install_pet_from_dir(root, &effective_dir)
}

/// Safely unpacks a local `.zip` archive file and installs the detected character into `root`.
pub fn install_pet_from_zip(root: &Path, zip_path: &Path) -> Result<PetPackDto, AmbraError> {
    let meta = std::fs::symlink_metadata(zip_path)
        .map_err(|e| io_err(&format!("Cannot read ZIP '{}'", zip_path.display()), e))?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(pack_err(
            "ZIP source must be a regular file (symlinks are not allowed)",
        ));
    }
    if ext_of(zip_path).as_deref() != Some("zip") {
        return Err(pack_err("Selected archive must have a .zip extension"));
    }
    if meta.len() > PET_MAX_BYTES {
        return Err(pack_err(format!(
            "ZIP archive exceeds the size limit of {} MB",
            PET_MAX_BYTES / (1024 * 1024)
        )));
    }
    std::fs::create_dir_all(root).map_err(|e| io_err("Cannot create pack root", e))?;
    let temp = TempDirGuard(root.join(format!(".extract-{}", ulid::Ulid::new())));
    std::fs::create_dir_all(&temp.0).map_err(|e| io_err("Cannot create extraction folder", e))?;
    let file = std::fs::File::open(zip_path)
        .map_err(|e| io_err(&format!("Cannot open ZIP '{}'", zip_path.display()), e))?;
    let effective_dir = extract_zip_safely(file, &temp.0)?;
    install_pet_from_dir(root, &effective_dir)
}

/// Validates a character folder authored by the user (native Ambra `pet.json`, Codex `8x9`
/// sprite-sheet pack, or DSH `assets/spritesheet.webp` repo) and copies it into `root`.
pub fn install_pet_from_dir(root: &Path, src: &Path) -> Result<PetPackDto, AmbraError> {
    let meta = std::fs::symlink_metadata(src)
        .map_err(|e| io_err(&format!("Cannot read pack folder '{}'", src.display()), e))?;
    if meta.file_type().is_symlink() || !meta.is_dir() {
        return Err(pack_err(format!(
            "Pack source '{}' must be a real folder (symlinks are not allowed)",
            src.display()
        )));
    }

    // Detect community Codex / DSH sprite-sheet folders first so repo-level files like
    // `install.ps1` or `LICENSE` do not block importing their validated spritesheet assets.
    if let Some(detected) = detect_community_spritesheet(src)? {
        return install_detected_community_sheet(root, detected);
    }

    let files = scan_source_dir(src, PET_ALLOWED_EXT, PET_MAX_BYTES)?;
    let manifest: PetManifest = read_json_manifest(&src.join(PET_MANIFEST))?;
    validate_pet_manifest(&manifest)?;
    for rel in referenced_assets(&manifest) {
        if !contains_rel(&files, Path::new(&rel)) {
            return Err(pack_err(format!("Referenced file '{rel}' is missing")));
        }
    }
    let dir = install_scanned(src, &files, root, &manifest.id)?;
    Ok(to_dto(&dir, manifest))
}

/// Creates a sprite character from one user-chosen image per emotion.
pub fn create_pet_from_images(
    root: &Path,
    req: &PetCreateRequest,
) -> Result<PetPackDto, AmbraError> {
    validate_text_field("Character name", &req.name, 40, true)?;
    if !req.states.contains_key("idle") {
        return Err(pack_err("An idle image is required"));
    }
    let mut total: u64 = 0;
    let mut sources: Vec<(String, PathBuf, String)> = Vec::new();
    for (emotion, src) in &req.states {
        if !PET_EMOTIONS.contains(&emotion.as_str()) {
            return Err(pack_err(format!("Unknown emotion '{emotion}'")));
        }
        let path = PathBuf::from(src);
        let meta = std::fs::symlink_metadata(&path)
            .map_err(|e| io_err(&format!("Cannot read image for '{emotion}'"), e))?;
        let ext = ext_of(&path).unwrap_or_default();
        if meta.file_type().is_symlink()
            || !meta.is_file()
            || !PET_IMAGE_EXT.contains(&ext.as_str())
        {
            return Err(pack_err(format!(
                "Image for '{emotion}' must be a png/jpg/jpeg/webp/gif/apng file"
            )));
        }
        total = total.saturating_add(meta.len());
        sources.push((emotion.clone(), path, ext));
    }
    if total > PET_MAX_BYTES {
        return Err(pack_err("Character images exceed 60 MB"));
    }

    let id = unique_id_from_name(root, &req.name, "pet");
    let mut manifest = PetManifest {
        schema: PET_SCHEMA,
        id: id.clone(),
        name: req.name.trim().to_string(),
        author: req.author.trim().to_string(),
        version: default_version(),
        renderer: PetRenderer::Sprite,
        sprite: Some(PetSpriteSpec {
            states: sources
                .iter()
                .map(|(emotion, _, ext)| (emotion.clone(), format!("{emotion}.{ext}")))
                .collect(),
            width: default_sprite_size(),
            height: default_sprite_size(),
        }),
        spritesheet: None,
        live2d: None,
        effects: Some(req.effects.clone()),
        lines: None,
    };
    if req.lines != PetLines::default() {
        manifest.lines = Some(req.lines.clone());
    }
    validate_pet_manifest(&manifest)?;

    let dir = root.join(&id);
    std::fs::create_dir_all(&dir).map_err(|e| io_err("Cannot create character folder", e))?;
    let result = (|| {
        for (emotion, src, ext) in &sources {
            std::fs::copy(src, dir.join(format!("{emotion}.{ext}")))
                .map_err(|e| io_err(&format!("Cannot copy image for '{emotion}'"), e))?;
        }
        write_json_pretty(&dir.join(PET_MANIFEST), &manifest)
    })();
    if let Err(err) = result {
        let _ = std::fs::remove_dir_all(&dir);
        return Err(err);
    }
    Ok(to_dto(&dir, manifest))
}

pub fn delete_pet(root: &Path, id: &str) -> Result<(), AmbraError> {
    remove_pack_dir(root, id)
}

/// Writes an editable example character folder (manifest + README only) and returns its path.
pub fn write_pet_template(templates_root: &Path) -> Result<PathBuf, AmbraError> {
    let dir = templates_root.join("pet-example");
    std::fs::create_dir_all(&dir).map_err(|e| io_err("Cannot create template folder", e))?;
    std::fs::write(dir.join(PET_MANIFEST), TEMPLATE_PET_JSON)
        .map_err(|e| io_err("Cannot write template", e))?;
    std::fs::write(dir.join("README.md"), TEMPLATE_PET_README)
        .map_err(|e| io_err("Cannot write template", e))?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn png(dir: &Path, name: &str) -> String {
        let p = dir.join(name);
        std::fs::write(&p, [137u8, 80, 78, 71]).unwrap();
        path_string(&p)
    }

    #[test]
    fn template_manifest_parses_and_needs_images() {
        let tmp = tempdir().unwrap();
        let tpl = write_pet_template(&tmp.path().join("templates")).unwrap();
        let manifest: PetManifest = read_json_manifest(&tpl.join(PET_MANIFEST)).unwrap();
        validate_pet_manifest(&manifest).unwrap();
        // The template intentionally ships without art, so installing it must fail cleanly.
        assert!(install_pet_from_dir(&tmp.path().join("pets"), &tpl).is_err());
        for rel in referenced_assets(&manifest) {
            png(&tpl, &rel);
        }
        let dto = install_pet_from_dir(&tmp.path().join("pets"), &tpl).unwrap();
        assert!(dto.state_paths.contains_key("idle"));
    }

    #[test]
    fn create_from_images_and_delete() {
        let tmp = tempdir().unwrap();
        let root = tmp.path().join("pets");
        let mut req = PetCreateRequest {
            name: "奶龙".into(),
            ..Default::default()
        };
        assert!(create_pet_from_images(&root, &req).is_err());
        req.states.insert("idle".into(), png(tmp.path(), "a.png"));
        req.states.insert("happy".into(), png(tmp.path(), "b.gif"));
        req.effects.hologram = true;
        req.lines.greeting.push("你好呀".into());
        let dto = create_pet_from_images(&root, &req).unwrap();
        assert!(dto.manifest.id.starts_with("pet-"));
        assert_eq!(
            dto.manifest.sprite.as_ref().unwrap().states["happy"],
            "happy.gif"
        );
        assert!(dto.manifest.effects.as_ref().unwrap().hologram);
        assert_eq!(list_pets(&root).unwrap().len(), 1);

        req.states.insert("dance".into(), png(tmp.path(), "c.png"));
        assert!(create_pet_from_images(&root, &req).is_err());
        req.states.remove("dance");
        req.states.insert("shy".into(), png(tmp.path(), "evil.exe"));
        assert!(create_pet_from_images(&root, &req).is_err());

        delete_pet(&root, &dto.manifest.id).unwrap();
        assert!(list_pets(&root).unwrap().is_empty());
    }

    #[test]
    fn live2d_manifest_rules() {
        let tmp = tempdir().unwrap();
        let src = tmp.path().join("src");
        std::fs::create_dir_all(src.join("model")).unwrap();
        let mut m = PetManifest {
            schema: 1,
            id: "my-l2d".into(),
            name: "L2D".into(),
            author: String::new(),
            version: "1.0.0".into(),
            renderer: PetRenderer::Live2d,
            sprite: None,
            spritesheet: None,
            live2d: Some(PetLive2dSpec {
                model: "model/x.model3.json".into(),
                scale: 1.0,
            }),
            effects: None,
            lines: None,
        };
        write_json_pretty(&src.join(PET_MANIFEST), &m).unwrap();
        let root = tmp.path().join("pets");
        assert!(install_pet_from_dir(&root, &src).is_err());
        std::fs::write(src.join("model").join("x.model3.json"), "{}").unwrap();
        std::fs::write(src.join("model").join("x.moc3"), [0u8; 4]).unwrap();
        let dto = install_pet_from_dir(&root, &src).unwrap();
        assert!(dto.model_path.unwrap().ends_with("x.model3.json"));

        m.live2d = Some(PetLive2dSpec {
            model: "model/x.json".into(),
            scale: 1.0,
        });
        assert!(validate_pet_manifest(&m).is_err());
        m.renderer = PetRenderer::Sprite;
        assert!(validate_pet_manifest(&m).is_err());
    }

    #[test]
    fn lines_are_bounded() {
        let lines = PetLines {
            greeting: vec!["x".repeat(201)],
            ..Default::default()
        };
        assert!(validate_lines(&lines).is_err());
        let lines = PetLines {
            idle: vec!["hi".into(); 51],
            ..Default::default()
        };
        assert!(validate_lines(&lines).is_err());
    }

    #[test]
    fn spritesheet_manifest_and_community_auto_import() {
        let tmp = tempdir().unwrap();
        let root = tmp.path().join("pets");

        // 1. Native Ambra spritesheet pack
        let native = tmp.path().join("native-sheet");
        std::fs::create_dir_all(&native).unwrap();
        std::fs::write(native.join("sheet.webp"), b"RIFFxxxxWEBP").unwrap();
        std::fs::write(native.join("ding.mp3"), b"ID3").unwrap();
        let mut m = PetManifest {
            schema: 1,
            id: "my-sheet".into(),
            name: "Sheet Pet".into(),
            author: "User".into(),
            version: "1.0.0".into(),
            renderer: PetRenderer::Spritesheet,
            sprite: None,
            spritesheet: Some(PetSpriteSheetSpec {
                image: "sheet.webp".into(),
                cols: 8,
                rows: 9,
                frame_width: 192,
                frame_height: 208,
                fps: 8,
                states: codex_default_sheet_states(),
                sound: Some("ding.mp3".into()),
                pixelated: true,
            }),
            live2d: None,
            effects: None,
            lines: None,
        };
        write_json_pretty(&native.join(PET_MANIFEST), &m).unwrap();
        let dto = install_pet_from_dir(&root, &native).unwrap();
        assert_eq!(dto.manifest.renderer, PetRenderer::Spritesheet);
        assert!(dto.spritesheet_path.unwrap().ends_with("sheet.webp"));
        assert!(dto.sound_path.unwrap().ends_with("ding.mp3"));

        // Invalid row/frame bounds rejected
        m.spritesheet
            .as_mut()
            .unwrap()
            .states
            .insert("happy".into(), PetSpriteSheetRow { row: 99, frames: 2 });
        assert!(validate_pet_manifest(&m).is_err());
        m.spritesheet
            .as_mut()
            .unwrap()
            .states
            .insert("happy".into(), PetSpriteSheetRow { row: 1, frames: 9 });
        assert!(validate_pet_manifest(&m).is_err());

        // 2. Cloned Codex repo root (e.g. cxk-codex-pet) with install.ps1 / LICENSE ignored
        let codex_repo = tmp.path().join("cxk-codex-pet");
        let pet_dir = codex_repo.join("pets").join("tieshan-kun");
        std::fs::create_dir_all(&pet_dir).unwrap();
        std::fs::write(codex_repo.join("install.ps1"), b"echo hi").unwrap();
        std::fs::write(codex_repo.join("LICENSE"), b"MIT").unwrap();
        std::fs::write(pet_dir.join("spritesheet.webp"), b"RIFFxxxxWEBP").unwrap();
        std::fs::write(
            pet_dir.join("pet.json"),
            r#"{"id":"tieshan-kun","displayName":"TieShan Kun","spritesheetPath":"spritesheet.webp"}"#,
        )
        .unwrap();
        let codex_dto = install_pet_from_dir(&root, &codex_repo).unwrap();
        assert_eq!(codex_dto.manifest.id, "tieshan-kun");
        assert_eq!(codex_dto.manifest.name, "TieShan Kun");
        assert_eq!(codex_dto.manifest.renderer, PetRenderer::Spritesheet);
        assert!(!Path::new(&codex_dto.dir).join("install.ps1").exists());
        assert!(codex_dto
            .spritesheet_path
            .unwrap()
            .ends_with("spritesheet.webp"));

        // 3. DSH repo layout (`assets/spritesheet.webp` + `assets/voice.mp3` + `kunpet.package.json`)
        let dsh_repo = tmp.path().join("dsh-kun-like-pet");
        std::fs::create_dir_all(dsh_repo.join("assets")).unwrap();
        std::fs::write(
            dsh_repo.join("assets").join("spritesheet.webp"),
            b"RIFFxxxxWEBP",
        )
        .unwrap();
        std::fs::write(dsh_repo.join("assets").join("voice.mp3"), b"ID3VOICE").unwrap();
        std::fs::write(
            dsh_repo.join("kunpet.package.json"),
            r#"{"name":"Kun Like 桌宠"}"#,
        )
        .unwrap();
        let dsh_dto = install_pet_from_dir(&root, &dsh_repo).unwrap();
        assert_eq!(dsh_dto.manifest.name, "Kun Like 桌宠");
        assert!(dsh_dto
            .spritesheet_path
            .unwrap()
            .ends_with("spritesheet.webp"));
        assert!(dsh_dto.sound_path.unwrap().ends_with("sound.mp3"));

        // 4. Codex path traversal attempt rejected
        let evil = tmp.path().join("evil-codex");
        std::fs::create_dir_all(&evil).unwrap();
        std::fs::write(
            evil.join("pet.json"),
            r#"{"id":"evil","displayName":"Evil","spritesheetPath":"../outside.webp"}"#,
        )
        .unwrap();
        assert!(install_pet_from_dir(&root, &evil).is_err());
    }

    #[test]
    fn zip_archive_unwraps_github_repo_rejects_zip_slip_and_installs_remote_sheet() {
        use std::io::Write;
        use zip::write::SimpleFileOptions;

        let tmp = tempdir().unwrap();
        let root = tmp.path().join("pets");

        // 1. Build a simulated GitHub "Download ZIP" wrapping `cxk-codex-pet-main/pets/tieshan-kun/...`
        let zip_path = tmp.path().join("cxk-codex-pet-main.zip");
        {
            let file = std::fs::File::create(&zip_path).unwrap();
            let mut zw = zip::ZipWriter::new(file);
            let opts = SimpleFileOptions::default();
            zw.start_file("cxk-codex-pet-main/install.ps1", opts)
                .unwrap();
            zw.write_all(b"echo ignored").unwrap();
            zw.start_file("cxk-codex-pet-main/pets/tieshan-kun/pet.json", opts)
                .unwrap();
            zw.write_all(
                br#"{"id":"tieshan-kun","displayName":"TieShan Kun","spritesheetPath":"spritesheet.webp"}"#,
            )
            .unwrap();
            zw.start_file("cxk-codex-pet-main/pets/tieshan-kun/spritesheet.webp", opts)
                .unwrap();
            zw.write_all(b"RIFF\x10\x00\x00\x00WEBPxxxx").unwrap();
            zw.finish().unwrap();
        }
        let dto = install_pet_from_zip(&root, &zip_path).unwrap();
        assert_eq!(dto.manifest.id, "tieshan-kun");
        assert_eq!(dto.manifest.name, "TieShan Kun");
        assert_eq!(dto.manifest.renderer, PetRenderer::Spritesheet);
        assert!(dto.spritesheet_path.unwrap().ends_with("spritesheet.webp"));

        // 2. Reject zip-slip (`../escape.txt`)
        let mut slip_buf = Vec::new();
        {
            let mut zw = zip::ZipWriter::new(Cursor::new(&mut slip_buf));
            let opts = SimpleFileOptions::default();
            zw.start_file("../escape.txt", opts).unwrap();
            zw.write_all(b"boom").unwrap();
            zw.finish().unwrap();
        }
        assert!(install_pet_from_zip_bytes(&root, &slip_buf).is_err());

        // 3. Direct remote spritesheet bytes install + reject HTML error pages
        let bad = RemoteSpriteSheetInstall {
            preferred_id: Some("firefly".into()),
            name: "流萤".into(),
            author: "legeling".into(),
            sheet_bytes: b"<html>404 Not Found</html>".to_vec(),
            sound_bytes: None,
        };
        assert!(install_pet_from_spritesheet_bytes(&root, &bad).is_err());

        let good = RemoteSpriteSheetInstall {
            preferred_id: Some("firefly-legeling".into()),
            name: "流萤".into(),
            author: "legeling".into(),
            sheet_bytes: b"RIFF\x10\x00\x00\x00WEBPabcd".to_vec(),
            sound_bytes: None,
        };
        let remote_dto = install_pet_from_spritesheet_bytes(&root, &good).unwrap();
        assert_eq!(remote_dto.manifest.id, "firefly-legeling");
        assert_eq!(remote_dto.manifest.name, "流萤");
        assert!(remote_dto
            .spritesheet_path
            .unwrap()
            .ends_with("spritesheet.webp"));
    }
}
