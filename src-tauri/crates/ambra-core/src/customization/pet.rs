//! Custom desktop-pet character packs (`<data_dir>/pets/<id>/pet.json`).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::{
    contains_rel, ext_of, install_scanned, io_err, pack_err, path_string, read_json_manifest,
    remove_pack_dir, require_pack_id, scan_source_dir, unique_id_from_name,
    validate_relative_asset, validate_text_field, write_json_pretty,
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
/// Images + Live2D runtime files (`.moc3`, `.model3.json`, `.motion3.json`, `.exp3.json`,
/// `.physics3.json` are all covered by `moc3`/`json`; `moc`/`mtn` cover Cubism 2 models).
pub const PET_ALLOWED_EXT: &[&str] = &[
    "json", "png", "jpg", "jpeg", "webp", "gif", "apng", "moc3", "moc", "mtn", "md", "txt",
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
    Live2d,
}

fn default_sprite_size() -> u32 {
    180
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
    let model_path = manifest
        .live2d
        .as_ref()
        .filter(|_| manifest.renderer == PetRenderer::Live2d)
        .map(|l| path_string(&dir.join(&l.model)));
    PetPackDto {
        manifest,
        dir: path_string(dir),
        state_paths,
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

/// Validates a character folder authored by the user and copies it into `root`.
pub fn install_pet_from_dir(root: &Path, src: &Path) -> Result<PetPackDto, AmbraError> {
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
}
