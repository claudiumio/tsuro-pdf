//! Migração de dados do rename `Tsuro` → `Tsuru`.
//!
//! Prefs, recents, positions, bookmarks e recovery moram numa pasta com o nome
//! do app, e o rename mudou esse nome. Na primeira abertura depois da
//! atualização o caminho novo ainda não existe e o antigo sim: copiamos o
//! antigo uma única vez e daí em diante tudo lê e grava no novo. O antigo fica
//! onde está — um nome novo não é motivo para apagar arquivo do usuário.

use std::path::{Component, Path, PathBuf};

/// Nome antigo do componente, quando ele carrega o nome do app.
fn old_name(name: &str) -> Option<&'static str> {
    match name {
        "Tsuru" => Some("Tsuro"),
        "tsuru" => Some("tsuro"),
        "TsuruPDF" => Some("TsuroPDF"),
        _ => None,
    }
}

/// Caminho antigo equivalente, ou `None` quando não há rename a fazer.
pub(crate) fn legacy_path(path: &Path) -> Option<PathBuf> {
    let mut out = PathBuf::new();
    let mut renamed = false;
    for component in path.components() {
        match component {
            Component::Normal(name) => match name.to_str().and_then(old_name) {
                Some(old) => {
                    out.push(old);
                    renamed = true;
                }
                None => out.push(name),
            },
            other => out.push(other.as_os_str()),
        }
    }
    renamed.then_some(out)
}

/// Adota o arquivo antigo quando o novo ainda não existe.
///
/// Melhor esforço de propósito: não conseguir migrar só significa começar do
/// padrão, e um erro aqui não pode impedir o app de abrir.
pub(crate) fn adopt_file(path: &Path) {
    let Some(old) = legacy_path(path) else {
        return;
    };
    if path.exists() || !old.is_file() {
        return;
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = std::fs::copy(&old, path);
}

/// Adota a pasta antiga quando a nova ainda não existe.
///
/// Só o recovery usa pasta; os demais stores são um arquivo só.
#[cfg(not(test))]
pub(crate) fn adopt_dir(path: &Path) {
    let Some(old) = legacy_path(path) else {
        return;
    };
    if path.exists() || !old.is_dir() {
        return;
    }
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = copy_tree(&old, path);
}

#[cfg(not(test))]
fn copy_tree(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_path_maps_only_the_app_component() {
        assert_eq!(
            legacy_path(Path::new(
                "/Users/x/Library/Application Support/Tsuru/prefs"
            )),
            Some(PathBuf::from(
                "/Users/x/Library/Application Support/Tsuro/prefs"
            ))
        );
        assert_eq!(
            legacy_path(Path::new("/home/x/.local/share/tsuru/recents")),
            Some(PathBuf::from("/home/x/.local/share/tsuro/recents"))
        );
    }

    /// No Windows a barra invertida separa componentes; no Unix não, então
    /// este caso só faz sentido lá.
    #[cfg(target_os = "windows")]
    #[test]
    fn legacy_path_maps_the_windows_install_component() {
        assert_eq!(
            legacy_path(Path::new(r"C:\Users\x\AppData\Local\TsuruPDF\recovery")),
            Some(PathBuf::from(r"C:\Users\x\AppData\Local\TsuroPDF\recovery"))
        );
    }

    #[test]
    fn legacy_path_is_none_without_the_app_component() {
        assert_eq!(legacy_path(Path::new("/tmp/tsuru-recovery")), None);
        assert_eq!(legacy_path(Path::new("/Applications/TsuruPDF.app")), None);
        assert_eq!(legacy_path(Path::new("/tmp/tsuro-prefs")), None);
    }
}
