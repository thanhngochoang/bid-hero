use crate::workspace::list_workspace_files;
use std::{
    fs::{self, File},
    io::{Read, Write},
    path::{Component, Path},
};
use zip::{write::SimpleFileOptions, ZipArchive, ZipWriter};

/// Export selected `.http` files (or all tracked `.http` files + `http-client.env.json` if `rel_files` is empty)
/// into a `.bid` archive (standard ZIP format).
pub fn export_bid_file(
    workspace_root: &Path,
    rel_files: &[String],
    output_bid_path: &Path,
) -> Result<usize, String> {
    let mut files_to_pack: Vec<String> = if rel_files.is_empty() {
        list_workspace_files(workspace_root)
            .map_err(|e| e.to_string())?
            .into_iter()
            .filter(|e| !e.is_draft)
            .map(|e| e.path)
            .collect()
    } else {
        rel_files.to_vec()
    };

    let shared_env = workspace_root.join("http-client.env.json");
    if shared_env.exists() && !files_to_pack.iter().any(|f| f == "http-client.env.json") {
        files_to_pack.push("http-client.env.json".to_string());
    }

    if let Some(parent) = output_bid_path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let file = File::create(output_bid_path).map_err(|e| e.to_string())?;
    let mut zip = ZipWriter::new(file);
    let options = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);

    let mut count = 0usize;
    for rel in files_to_pack {
        let full = workspace_root.join(&rel);
        if !full.is_file() {
            continue;
        }
        let bytes = fs::read(&full).map_err(|e| e.to_string())?;
        zip.start_file(&rel, options).map_err(|e| e.to_string())?;
        zip.write_all(&bytes).map_err(|e| e.to_string())?;
        count += 1;
    }

    zip.finish().map_err(|e| e.to_string())?;
    Ok(count)
}

/// Import a `.bid` (ZIP) archive into `workspace_root`, extracting `.http` and `http-client.env.json` safely.
pub fn import_bid_file(workspace_root: &Path, bid_path: &Path) -> Result<Vec<String>, String> {
    let file = File::open(bid_path).map_err(|e| e.to_string())?;
    let mut archive = ZipArchive::new(file).map_err(|e| format!("Invalid .bid archive: {e}"))?;
    let mut imported = Vec::new();

    for i in 0..archive.len() {
        let mut entry = archive.by_index(i).map_err(|e| e.to_string())?;
        if entry.is_dir() {
            continue;
        }
        let Some(rel_path) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
            continue;
        };
        if rel_path
            .components()
            .any(|c| matches!(c, Component::ParentDir | Component::RootDir))
        {
            continue;
        }

        let name_str = rel_path.to_string_lossy().to_string();
        if !(name_str.ends_with(".http") || name_str == "http-client.env.json") {
            continue;
        }

        let target = workspace_root.join(&rel_path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        let mut buf = Vec::new();
        entry.read_to_end(&mut buf).map_err(|e| e.to_string())?;
        fs::write(&target, buf).map_err(|e| e.to_string())?;
        imported.push(name_str);
    }

    Ok(imported)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exports_and_imports_bid_zip_bundle() {
        let src_dir = std::env::temp_dir().join("bid_bundle_src_test");
        let dst_dir = std::env::temp_dir().join("bid_bundle_dst_test");
        let _ = fs::remove_dir_all(&src_dir);
        let _ = fs::remove_dir_all(&dst_dir);
        fs::create_dir_all(&src_dir).unwrap();
        fs::create_dir_all(&dst_dir).unwrap();

        fs::write(src_dir.join("users.http"), "### List\nGET https://example.com/users\n").unwrap();
        fs::write(src_dir.join("scratch.http.tmp"), "### Draft\nGET https://example.com\n").unwrap();
        fs::write(src_dir.join("http-client.env.json"), r#"{"dev":{"baseUrl":"https://example.com"}}"#).unwrap();

        let bid_file = src_dir.join("collection.bid");
        let count = export_bid_file(&src_dir, &[], &bid_file).unwrap();
        assert_eq!(count, 2); // users.http + http-client.env.json (draft excluded)

        let imported = import_bid_file(&dst_dir, &bid_file).unwrap();
        assert_eq!(imported.len(), 2);
        assert!(dst_dir.join("users.http").exists());
        assert!(!dst_dir.join("scratch.http.tmp").exists());

        let _ = fs::remove_dir_all(&src_dir);
        let _ = fs::remove_dir_all(&dst_dir);
    }
}
