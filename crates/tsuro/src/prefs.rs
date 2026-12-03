//! Preferências do Tsuru (`theme=system|dark|light`, `lang=pt|en`).
//!
//! Mesmo padrão de `recents_file()` em `browse.rs`: `TSURO_PREFS` vence,
//! depois macOS `~/Library/Application Support/Tsuru/prefs`, `$XDG_DATA_HOME`,
//! e os caminhos antigos (`Tsuro`) são adotados uma vez por `crate::legacy`.
//! `~/.local/share`, por fim o temp dir. Leitura cega: qualquer erro → padrão.
//! Arquivo antigo só com `theme=` continua válido (`lang` cai para PT).
//! `theme` ausente ou inválido cai em `system` (o padrão), não mais em `dark`.

#[cfg(test)]
use std::cell::RefCell;
use std::path::PathBuf;

use crate::i18n::Lang;

/// Preferência de tema da janela: `System` segue a aparência do SO (padrão);
/// `Dark`/`Light` fixam. O `kiri::Theme` renderizado sai da resolução desta
/// preferência (`session::resolve_theme`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemePref {
    #[default]
    System,
    Dark,
    Light,
}

#[cfg(test)]
thread_local! {
    static PREFS_PATH: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    static SCRATCH: crate::test_store::ScratchStore =
        crate::test_store::ScratchStore::new("tsuro-prefs-test");
}

#[cfg(test)]
pub fn with_prefs_path<R>(path: PathBuf, f: impl FnOnce() -> R) -> R {
    // Bloco aninhado volta ao caminho de fora ao sair, não ao padrão.
    let previous = PREFS_PATH.with(|slot| slot.borrow_mut().replace(path));
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
    PREFS_PATH.with(|slot| *slot.borrow_mut() = previous);
    match result {
        Ok(value) => value,
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

pub fn prefs_file() -> PathBuf {
    #[cfg(test)]
    {
        if let Some(p) = PREFS_PATH.with(|slot| slot.borrow().clone()) {
            return p;
        }
    }
    if let Some(p) = std::env::var_os("TSURO_PREFS") {
        return PathBuf::from(p);
    }
    #[cfg(test)]
    {
        // Sem override: arquivo descartável da thread de teste — a suíte não
        // lê nem grava as preferências reais do usuário.
        SCRATCH.with(crate::test_store::ScratchStore::path)
    }
    #[cfg(not(test))]
    {
        if cfg!(target_os = "macos") {
            if let Some(home) = std::env::var_os("HOME") {
                return PathBuf::from(home).join("Library/Application Support/Tsuru/prefs");
            }
        }
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
            return PathBuf::from(xdg).join("tsuru/prefs");
        }
        if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
            return PathBuf::from(home).join(".local/share/tsuru/prefs");
        }
        std::env::temp_dir().join("tsuro-prefs")
    }
}

pub fn read_theme_pref() -> ThemePref {
    pairs()
        .into_iter()
        .find(|(k, _)| k == "theme")
        .map(|(_, v)| v)
        .map(|v| match v.as_str() {
            "dark" => ThemePref::Dark,
            "light" => ThemePref::Light,
            _ => ThemePref::System,
        })
        .unwrap_or_default()
}

pub fn save_theme_pref(pref: ThemePref) -> std::io::Result<()> {
    write_prefs(pref, read_lang(), read_annot_color_pref())
}

pub fn read_lang() -> Lang {
    pairs()
        .into_iter()
        .find(|(k, _)| k == "lang")
        .map(|(_, v)| v)
        .map(|v| match v.as_str() {
            "en" => Lang::En,
            _ => Lang::Pt,
        })
        .unwrap_or_default()
}

pub fn save_lang(lang: Lang) -> std::io::Result<()> {
    write_prefs(read_theme_pref(), lang, read_annot_color_pref())
}

/// Cor preferida para novas marcações (#132, F-MARC-05). `None` = sem
/// preferência salva (usa default por tipo). Valor desconhecido → `None`.
pub fn read_annot_color_pref() -> Option<crate::session::AnnotColor> {
    pairs()
        .into_iter()
        .find(|(k, _)| k == "annot_color")
        .and_then(|(_, v)| crate::session::AnnotColor::parse(&v))
}

pub fn save_annot_color_pref(color: crate::session::AnnotColor) -> std::io::Result<()> {
    write_prefs(read_theme_pref(), read_lang(), Some(color))
}

/// "Padrão" no seletor de cor (#132): apaga a chave `annot_color` do prefs,
/// para a próxima sessão voltar aos defaults por tipo.
pub fn clear_annot_color_pref() -> std::io::Result<()> {
    write_prefs(read_theme_pref(), read_lang(), None)
}

fn pairs() -> Vec<(String, String)> {
    let file = prefs_file();
    crate::legacy::adopt_file(&file);
    let Ok(raw) = std::fs::read_to_string(file) else {
        return Vec::new();
    };
    raw.lines()
        .filter_map(|line| {
            let (k, v) = line.split_once('=')?;
            Some((k.trim().to_string(), v.trim().to_string()))
        })
        .collect()
}

fn write_prefs(
    pref: ThemePref,
    lang: Lang,
    annot_color: Option<crate::session::AnnotColor>,
) -> std::io::Result<()> {
    let file = prefs_file();
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let theme = match pref {
        ThemePref::System => "system",
        ThemePref::Dark => "dark",
        ThemePref::Light => "light",
    };
    let lang = match lang {
        Lang::Pt => "pt",
        Lang::En => "en",
    };
    let mut body = format!("theme={theme}\nlang={lang}\n");
    if let Some(color) = annot_color {
        body.push_str(&format!("annot_color={}\n", color.as_str()));
    }
    crate::io_atomic::write_file(&file, body)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_prefs(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "tsuro-prefs-unit-{}-{}-{name}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0),
        ))
    }

    #[test]
    fn missing_or_garbage_prefs_read_system() {
        let path = temp_prefs("missing");
        let _ = std::fs::remove_file(&path);
        with_prefs_path(path.clone(), || {
            assert_eq!(read_theme_pref(), ThemePref::System);
            std::fs::write(&path, "theme=banana\n").unwrap();
            assert_eq!(read_theme_pref(), ThemePref::System);
        });
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn theme_pref_roundtrips_through_file() {
        for pref in [ThemePref::System, ThemePref::Dark, ThemePref::Light] {
            let path = temp_prefs("roundtrip");
            with_prefs_path(path.clone(), || {
                save_theme_pref(pref).unwrap();
                assert_eq!(read_theme_pref(), pref);
            });
            let _ = std::fs::remove_file(&path);
        }
    }

    #[test]
    fn lang_roundtrips_and_preserves_theme_pref() {
        let path = temp_prefs("lang");
        with_prefs_path(path.clone(), || {
            assert_eq!(read_lang(), Lang::Pt);
            save_theme_pref(ThemePref::Light).unwrap();
            save_lang(Lang::En).unwrap();
            assert_eq!(read_lang(), Lang::En);
            assert_eq!(read_theme_pref(), ThemePref::Light);
            save_theme_pref(ThemePref::Dark).unwrap();
            assert_eq!(read_lang(), Lang::En);
            assert_eq!(read_theme_pref(), ThemePref::Dark);
        });
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn legacy_theme_only_file_reads_pt() {
        let path = temp_prefs("legacy");
        with_prefs_path(path.clone(), || {
            std::fs::write(&path, "theme=light\n").unwrap();
            assert_eq!(read_theme_pref(), ThemePref::Light);
            assert_eq!(read_lang(), Lang::Pt);
        });
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn annot_color_pref_roundtrips_and_unknown_reads_as_unset() {
        let path = temp_prefs("annot-color");
        let _ = std::fs::remove_file(&path);
        with_prefs_path(path.clone(), || {
            use crate::session::AnnotColor;
            assert_eq!(read_annot_color_pref(), None, "sem chave, sem preferência");
            save_annot_color_pref(AnnotColor::Orange).unwrap();
            assert_eq!(read_annot_color_pref(), Some(AnnotColor::Orange));
            // Valor desconhecido não vira uma cor: quem chama cai no default
            // do tipo, e o prefs não força Amarelo em sublinhado/riscado.
            std::fs::write(&path, "theme=dark\nlang=pt\nannot_color=purple\n").unwrap();
            assert_eq!(read_annot_color_pref(), None);
            std::fs::write(&path, "theme=dark\nlang=pt\nannot_color=\n").unwrap();
            assert_eq!(read_annot_color_pref(), None);
            // Trocar tema não perde a cor já escolhida.
            save_annot_color_pref(AnnotColor::Green).unwrap();
            save_theme_pref(ThemePref::Light).unwrap();
            assert_eq!(read_annot_color_pref(), Some(AnnotColor::Green));
            // "Padrão" no seletor apaga a chave: a próxima sessão volta aos
            // defaults por tipo em vez de herdar a última cor.
            clear_annot_color_pref().unwrap();
            assert_eq!(read_annot_color_pref(), None);
            let saved = std::fs::read_to_string(&path).unwrap();
            assert!(
                !saved.contains("annot_color"),
                "prefs sem a chave depois do padrão: {saved:?}"
            );
            assert_eq!(read_theme_pref(), ThemePref::Light, "tema fica: {saved:?}");
        });
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn write_prefs_leaves_no_tmp() {
        let path = temp_prefs("no-tmp");
        let _ = std::fs::remove_file(&path);
        with_prefs_path(path.clone(), || {
            save_theme_pref(ThemePref::Dark).unwrap();
            assert_eq!(read_theme_pref(), ThemePref::Dark);
            let tmp = path.with_file_name(format!(
                "{}.tmp",
                path.file_name().unwrap().to_string_lossy()
            ));
            assert!(!tmp.exists());
        });
        let _ = std::fs::remove_file(&path);
    }
}
