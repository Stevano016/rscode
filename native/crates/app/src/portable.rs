//! bootstrap-node.ts `configurePortable`: a `data` folder beside the installation on Windows and Linux
//! (`<applicationName>-portable-data` beside the app bundle on macOS), or the folder `VSCODE_PORTABLE` names, holds
//! the user data, the extensions, argv.json and, port decision, the shared data; its `tmp` folder, when there is one,
//! the temp files. An installed build (product.json `target`, set by the user setup) is never portable.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde_json::Value;

static DATA: OnceLock<Option<PathBuf>> = OnceLock::new();

/// The portable data folder; `None` outside portable mode and before `configure`.
pub fn data() -> Option<&'static Path> {
    DATA.get().and_then(Option::as_deref)
}

/// Decides portable mode once at startup: `VSCODE_PORTABLE` is set to the data folder for the extension host and the
/// processes it starts (and removed otherwise), and `data/tmp` becomes the temp folder when it exists.
pub fn configure() -> Option<&'static Path> {
    let data = DATA.get_or_init(|| {
        let exe = std::env::current_exe().ok()?;
        portable_data(std::env::var_os("VSCODE_PORTABLE").map(PathBuf::from), &exe)
    });
    let temp = data.as_ref().map(|data| data.join("tmp")).filter(|temp| temp.exists());
    // SAFETY: called first thing in `main`, before the app starts any other thread.
    unsafe {
        match data {
            Some(data) => std::env::set_var("VSCODE_PORTABLE", data),
            None => std::env::remove_var("VSCODE_PORTABLE"),
        }
        if let Some(temp) = temp {
            if cfg!(windows) {
                std::env::set_var("TMP", &temp);
                std::env::set_var("TEMP", &temp);
            } else {
                std::env::set_var("TMPDIR", &temp);
            }
        }
    }
    data.as_deref()
}

/// `getPortableDataPath` and `isPortable` for the binary at `exe`: the folder `VSCODE_PORTABLE` names, else the default
/// one of a packaged app; portable when it exists and the product has no `target`. A run from the checkout has no
/// default folder.
fn portable_data(from_env: Option<PathBuf>, exe: &Path) -> Option<PathBuf> {
    let app = bundled_app(exe);
    let product: Value = app.as_ref().and_then(|app| std::fs::read(app.join("product.json")).ok()).and_then(|bytes| serde_json::from_slice(&bytes).ok()).unwrap_or_default();
    if product.get("target").is_some() {
        return None;
    }
    let data = from_env.or_else(|| app.and_then(|_| default_data(exe, &product)))?;
    data.exists().then_some(data)
}

/// The packaged app's `resources/app` (`Contents/Resources/app` in the macOS bundle), as `main` finds it.
fn bundled_app(exe: &Path) -> Option<PathBuf> {
    let app = if cfg!(target_os = "macos") { exe.parent()?.parent()?.join("Resources/app") } else { exe.parent()?.join("resources/app") };
    app.join("product.json").is_file().then_some(app)
}

/// `getPortableDataPath` without `VSCODE_PORTABLE`: `<installation>/data`, or on macOS `product.portable`
/// (else `<applicationName>-portable-data`) beside the app bundle.
fn default_data(exe: &Path, product: &Value) -> Option<PathBuf> {
    if !cfg!(target_os = "macos") {
        return Some(exe.parent()?.join("data"));
    }
    let bundle = exe.parent()?.parent()?.parent()?;
    let name = match product.get("portable").and_then(Value::as_str) {
        Some(name) => name.to_string(),
        None => format!("{}-portable-data", product.get("applicationName").and_then(Value::as_str).unwrap_or("rscode")),
    };
    Some(bundle.parent()?.join(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A packaged app laid out as `main` finds it, with `product` as its product.json; returns the binary's path.
    fn packaged(root: &Path, product: Value) -> PathBuf {
        let (exe, app) = if cfg!(target_os = "macos") {
            let contents = root.join("RSCode.app/Contents");
            (contents.join("MacOS/rscode"), contents.join("Resources/app"))
        } else {
            (root.join("rscode.exe"), root.join("resources/app"))
        };
        std::fs::create_dir_all(&app).unwrap();
        std::fs::write(app.join("product.json"), product.to_string()).unwrap();
        exe
    }

    fn temp_root(name: &str) -> PathBuf {
        let root = std::env::temp_dir().join(format!("rscode-portable-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        root
    }

    fn default_folder(root: &Path) -> PathBuf {
        if cfg!(target_os = "macos") { root.join("rscode-portable-data") } else { root.join("data") }
    }

    #[test]
    fn the_data_folder_beside_the_installation_makes_it_portable() {
        let root = temp_root("default");
        let exe = packaged(&root, serde_json::json!({ "applicationName": "rscode" }));
        assert_eq!(portable_data(None, &exe), None, "no data folder, not portable");
        std::fs::create_dir_all(default_folder(&root)).unwrap();
        assert_eq!(portable_data(None, &exe), Some(default_folder(&root)));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn vscode_portable_names_the_folder_and_must_exist() {
        let root = temp_root("env");
        let exe = packaged(&root, serde_json::json!({ "applicationName": "rscode" }));
        let elsewhere = root.join("elsewhere");
        assert_eq!(portable_data(Some(elsewhere.clone()), &exe), None);
        std::fs::create_dir_all(&elsewhere).unwrap();
        assert_eq!(portable_data(Some(elsewhere.clone()), &exe), Some(elsewhere));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn an_installed_build_is_never_portable() {
        let root = temp_root("installed");
        let exe = packaged(&root, serde_json::json!({ "applicationName": "rscode", "target": "user" }));
        std::fs::create_dir_all(default_folder(&root)).unwrap();
        assert_eq!(portable_data(None, &exe), None);
        assert_eq!(portable_data(Some(default_folder(&root)), &exe), None);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn a_checkout_run_is_portable_only_with_vscode_portable() {
        let root = temp_root("checkout");
        let exe = root.join("target/release/rscode.exe");
        std::fs::create_dir_all(root.join("target/release/data")).unwrap();
        assert_eq!(portable_data(None, &exe), None);
        assert_eq!(portable_data(Some(root.clone()), &exe), Some(root.clone()));
        std::fs::remove_dir_all(&root).unwrap();
    }
}
