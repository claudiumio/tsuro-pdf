//! Marcadores pessoais de página (#134, F-MARC-07).
//!
//! Persistência local independente de `positions`, `recents` e diários de
//! recuperação. Cada marcador é `(path, page, note?)` identificado pela
//! mesma identidade `(size, mtime_ns)` usada em `positions.rs`: se o PDF
//! muda externamente, os marcadores não são reaplicados em silêncio.
//!
//! Formato (uma entrada por linha, mais recente primeiro, máx 50):
//! `página\tnota\ttamanho\tmtime\tcaminho` com `\`/`\t`/`\n` escapados
//! no caminho e na nota. Linha malformada é ignorada, nunca derruba a leitura.
//! A escrita poda a linha cuja identidade não confere mais com o arquivo.
//!
//! Toggle policy: criar marcador numa página que já tem um remove o existente
//! (sem duplicata silenciosa). Nota vazia ou só-espaço é tratada como `None`.

use std::path::{Path, PathBuf};

use crate::page::PageNo;
use crate::positions::{escape_field, escape_path, file_identity, unescape_field, unescape_path};

/// Marcadores guardados no arquivo, todos os documentos somados (cap LRU).
const MAX_BOOKMARKS: usize = 50;

/// Um marcador pessoal: página + nota opcional.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bookmark {
    pub page: PageNo,
    /// Nota curta do usuário; `None` ou vazio = sem nota.
    pub note: Option<String>,
}

/// Entrada persistida: caminho + identidade + marcador.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BookmarkEntry {
    pub path: PathBuf,
    pub size: u64,
    pub mtime: u64,
    pub bookmark: Bookmark,
}

#[cfg(test)]
use std::cell::RefCell;

#[cfg(test)]
thread_local! {
    static BOOKMARKS_PATH: RefCell<Option<PathBuf>> = const { RefCell::new(None) };
    static SCRATCH: crate::test_store::ScratchStore =
        crate::test_store::ScratchStore::new("tsuro-bookmarks-test");
}

#[cfg(test)]
pub fn with_bookmarks_path<R>(path: PathBuf, f: impl FnOnce() -> R) -> R {
    let previous = BOOKMARKS_PATH.with(|slot| slot.borrow_mut().replace(path));
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(f));
    BOOKMARKS_PATH.with(|slot| *slot.borrow_mut() = previous);
    match result {
        Ok(value) => value,
        Err(panic) => std::panic::resume_unwind(panic),
    }
}

fn bookmarks_file() -> PathBuf {
    #[cfg(test)]
    {
        if let Some(p) = BOOKMARKS_PATH.with(|slot| slot.borrow().clone()) {
            return p;
        }
    }
    if let Some(p) = std::env::var_os("TSURO_BOOKMARKS") {
        return PathBuf::from(p);
    }
    #[cfg(test)]
    {
        SCRATCH.with(crate::test_store::ScratchStore::path)
    }
    #[cfg(not(test))]
    {
        if cfg!(target_os = "macos") {
            if let Some(home) = std::env::var_os("HOME") {
                return PathBuf::from(home).join("Library/Application Support/Tsuru/bookmarks");
            }
        }
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
            return PathBuf::from(xdg).join("tsuru/bookmarks");
        }
        if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
            return PathBuf::from(home).join(".local/share/tsuru/bookmarks");
        }
        std::env::temp_dir().join("tsuro-bookmarks")
    }
}

fn encode_entry(entry: &BookmarkEntry) -> String {
    let note = entry.bookmark.note.as_deref().unwrap_or("");
    format!(
        "{}\t{}\t{}\t{}\t{}",
        entry.bookmark.page.index(),
        escape_field(note),
        entry.size,
        entry.mtime,
        escape_path(&entry.path),
    )
}

fn decode_entry(line: &str) -> Option<BookmarkEntry> {
    // 5 campos: página, nota, tamanho, mtime, caminho.
    let fields: Vec<&str> = line.split('\t').collect();
    let [page, note, size, mtime, path] = match fields[..] {
        [page, note, size, mtime, path] => [page, note, size, mtime, path],
        _ => return None,
    };
    let page_index = page.parse::<u32>().ok()?;
    let size = size.parse::<u64>().ok()?;
    let mtime = mtime.parse::<u64>().ok()?;
    let path = unescape_path(path);
    if path.as_os_str().is_empty() {
        return None;
    }
    let note_raw = unescape_field(note);
    let trimmed = note_raw.trim();
    let note = if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    };
    Some(BookmarkEntry {
        path,
        size,
        mtime,
        bookmark: Bookmark {
            page: PageNo::from_index(page_index),
            note,
        },
    })
}

/// Lê todas as entradas (mais recente primeiro). Arquivo ausente é lista
/// vazia; qualquer outro erro de leitura sobe para o chamador, que não pode
/// reescrever a lista a partir de algo que não conseguiu ler. Linha malformada
/// é ignorada.
pub fn read_bookmarks() -> std::io::Result<Vec<BookmarkEntry>> {
    let file = bookmarks_file();
    crate::legacy::adopt_file(&file);
    let raw = match std::fs::read_to_string(file) {
        Ok(raw) => raw,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    Ok(raw.lines().filter_map(decode_entry).collect())
}

pub fn save_bookmarks(entries: &[BookmarkEntry]) -> std::io::Result<()> {
    let file = bookmarks_file();
    if let Some(parent) = file.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut body = String::new();
    // Poda antes do teto: a linha cuja identidade não confere com o arquivo
    // não volta a casar em nenhuma abertura, então guardá-la só ocuparia um dos
    // `MAX_BOOKMARKS` slots e empurraria marcadores vivos para fora. Cortar
    // antes de podar é o que derruba marcador vivo.
    let mut rows: Vec<(&BookmarkEntry, bool)> = Vec::with_capacity(entries.len());
    for entry in entries {
        match identity_state(entry) {
            Some(true) => rows.push((entry, true)),
            Some(_) => {}
            None => rows.push((entry, false)),
        }
    }
    // A linha que não respondeu fica, mas não disputa vaga com quem conferiu:
    // com `n` linhas verificadas, as desconhecidas só ocupam as `MAX - n`
    // restantes, senão muitos volumes desmontados cortariam marcadores vivos.
    let mut room_for_unknown =
        MAX_BOOKMARKS.saturating_sub(rows.iter().filter(|(_, verified)| *verified).count());
    let mut written = 0;
    for (entry, verified) in rows {
        if written == MAX_BOOKMARKS {
            break;
        }
        if !verified {
            if room_for_unknown == 0 {
                continue;
            }
            room_for_unknown -= 1;
        }
        body.push_str(&encode_entry(entry));
        body.push('\n');
        written += 1;
    }
    crate::io_atomic::write_file(&file, body)
}

/// Identidade atual do arquivo confere com a entrada salva.
fn identity_matches(entry: &BookmarkEntry, current: Option<(u64, u64)>) -> bool {
    match current {
        Some((size, mtime)) => {
            entry.size == size && crate::positions::mtime_matches(entry.mtime, mtime)
        }
        None => false,
    }
}

/// A linha ainda pode voltar a casar? `Some(true)` identidade confere,
/// `Some(false)` o arquivo mudou, `None` não deu para perguntar (disco
/// desmontado, arquivo travado, permissão negada). Apagar no `None` perderia
/// marcador do usuário por um erro passageiro.
fn identity_state(entry: &BookmarkEntry) -> Option<bool> {
    file_identity(&entry.path).map(|current| identity_matches(entry, Some(current)))
}

/// Busca marcador válido para `path`: identidade precisa conferir.
pub fn find_bookmarks<'a>(entries: &'a [BookmarkEntry], path: &Path) -> Vec<&'a Bookmark> {
    let identity = file_identity(path);
    entries
        .iter()
        .filter(|e| e.path == path && identity_matches(e, identity))
        .map(|e| &e.bookmark)
        .collect()
}

/// Toggle: adiciona se não existe, remove se já existe na mesma página.
/// Retorna `true` se adicionou, `false` se removeu.
///
/// O teto de `MAX_BOOKMARKS` não é aplicado aqui: cortar antes da poda da
/// escrita derrubaria marcador vivo que a poda liberaria. Quem limita é
/// `save_bookmarks`, que poda e depois corta.
pub fn toggle_bookmark(
    mut entries: Vec<BookmarkEntry>,
    path: PathBuf,
    bookmark: Bookmark,
    identity: (u64, u64),
) -> (Vec<BookmarkEntry>, bool) {
    // Só a entrada com a identidade atual conta como o marcador desta página:
    // uma linha de quando o arquivo era outro não bloqueia a criação.
    let before = entries.len();
    entries.retain(|e| {
        !(e.path == path && e.bookmark.page == bookmark.page && identity_matches(e, Some(identity)))
    });
    let removed = entries.len() < before;

    if removed {
        // Toggle off: já removido acima.
        (entries, false)
    } else {
        // Toggle on: insere no topo (mais recente primeiro).
        entries.insert(
            0,
            BookmarkEntry {
                path,
                size: identity.0,
                mtime: identity.1,
                bookmark,
            },
        );
        (entries, true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_bookmarks(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "tsuro-bookmarks-unit-{}-{}-{name}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0),
        ))
    }

    fn entry(path: &str, page: u32, note: Option<&str>) -> BookmarkEntry {
        BookmarkEntry {
            path: PathBuf::from(path),
            size: 100,
            mtime: 200,
            bookmark: Bookmark {
                page: PageNo::from_index(page),
                note: note.map(|s| s.to_string()),
            },
        }
    }

    /// PDF real de teste: `save_bookmarks` poda a linha cuja identidade não
    /// confere com o arquivo em disco, então só caminho existente sobrevive à
    /// escrita.
    fn temp_pdf(name: &str) -> (PathBuf, u64, u64) {
        let path = std::env::temp_dir().join(format!(
            "tsuro-bookmarks-pdf-{}-{name}.pdf",
            std::process::id()
        ));
        std::fs::write(&path, b"%PDF-1.4\n").unwrap();
        let (size, mtime) = file_identity(&path).expect("arquivo de teste tem identidade");
        (path, size, mtime)
    }

    fn entry_on(pdf: &(PathBuf, u64, u64), page: u32, note: Option<&str>) -> BookmarkEntry {
        BookmarkEntry {
            path: pdf.0.clone(),
            size: pdf.1,
            mtime: pdf.2,
            bookmark: Bookmark {
                page: PageNo::from_index(page),
                note: note.map(|s| s.to_string()),
            },
        }
    }

    #[test]
    fn missing_or_garbage_reads_empty() {
        let path = temp_bookmarks("missing");
        let _ = std::fs::remove_file(&path);
        with_bookmarks_path(path.clone(), || {
            assert!(read_bookmarks().unwrap().is_empty());
            std::fs::write(&path, "lixo\n1\t\n").unwrap();
            assert!(read_bookmarks().unwrap().is_empty());
        });
        let _ = std::fs::remove_file(&path);
    }

    #[test]
    fn roundtrip_with_and_without_note() {
        let path = temp_bookmarks("roundtrip");
        let _ = std::fs::remove_file(&path);
        let a = temp_pdf("roundtrip-a");
        let b = temp_pdf("roundtrip-b");
        with_bookmarks_path(path.clone(), || {
            let entries = vec![
                entry_on(&a, 5, Some("Capítulo importante")),
                entry_on(&b, 0, None),
            ];
            save_bookmarks(&entries).unwrap();
            let back = read_bookmarks().unwrap();
            assert_eq!(back.len(), 2);
            assert_eq!(back[0].bookmark.page, PageNo::from_index(5));
            assert_eq!(
                back[0].bookmark.note.as_deref(),
                Some("Capítulo importante")
            );
            assert_eq!(back[1].bookmark.page, PageNo::from_index(0));
            assert_eq!(back[1].bookmark.note, None);
        });
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&a.0);
        let _ = std::fs::remove_file(&b.0);
    }

    #[test]
    fn toggle_adds_and_removes() {
        let entries = vec![entry("/doc/a.pdf", 3, Some("Nota"))];
        let identity = (100u64, 200u64);

        // Toggle off: mesma página → remove.
        let (result, added) = toggle_bookmark(
            entries.clone(),
            PathBuf::from("/doc/a.pdf"),
            Bookmark {
                page: PageNo::from_index(3),
                note: Some("Outra".to_string()),
            },
            identity,
        );
        assert!(!added);
        assert!(result.is_empty());

        // Toggle on: página nova → adiciona no topo.
        let (result, added) = toggle_bookmark(
            entries,
            PathBuf::from("/doc/a.pdf"),
            Bookmark {
                page: PageNo::from_index(7),
                note: None,
            },
            identity,
        );
        assert!(added);
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].bookmark.page, PageNo::from_index(7));
    }

    #[test]
    fn cap_truncates_at_max() {
        let path = temp_bookmarks("cap");
        let _ = std::fs::remove_file(&path);
        let pdfs: Vec<_> = (0..(MAX_BOOKMARKS + 5))
            .map(|i| temp_pdf(&format!("cap-{i}")))
            .collect();
        with_bookmarks_path(path.clone(), || {
            let mut entries = Vec::new();
            for (i, pdf) in pdfs.iter().enumerate() {
                let (new_entries, _) = toggle_bookmark(
                    entries,
                    pdf.0.clone(),
                    Bookmark {
                        page: PageNo::from_index(i as u32),
                        note: None,
                    },
                    (pdf.1, pdf.2),
                );
                entries = new_entries;
            }
            assert_eq!(
                entries.len(),
                MAX_BOOKMARKS + 5,
                "o toggle não corta: quem corta é a escrita"
            );
            save_bookmarks(&entries).unwrap();
            let back = read_bookmarks().unwrap();
            assert_eq!(back.len(), MAX_BOOKMARKS);
            assert_eq!(
                back[0].bookmark.page,
                PageNo::from_index((MAX_BOOKMARKS + 4) as u32),
                "os mais recentes ficam"
            );
        });
        let _ = std::fs::remove_file(&path);
        for pdf in &pdfs {
            let _ = std::fs::remove_file(&pdf.0);
        }
    }

    /// O teto tem que valer sobre linhas vivas: cortar antes de podar deixa a
    /// linha morta ocupando um slot e derruba marcador vivo do usuário.
    #[test]
    fn cap_applies_after_the_prune_so_live_rows_survive() {
        let store = temp_bookmarks("cap-order");
        let _ = std::fs::remove_file(&store);
        let pdf = temp_pdf("cap-order");
        let mut dead = entry_on(&pdf, 899, None);
        dead.mtime = pdf.2 + 1;

        with_bookmarks_path(store.clone(), || {
            let mut seeded = vec![dead];
            seeded.extend((0..MAX_BOOKMARKS).map(|page| entry_on(&pdf, page as u32, None)));
            let body: String = seeded
                .iter()
                .map(|e| format!("{}\n", encode_entry(e)))
                .collect();
            std::fs::write(&store, body).unwrap();

            let (updated, added) = toggle_bookmark(
                read_bookmarks().unwrap(),
                pdf.0.clone(),
                Bookmark {
                    page: PageNo::from_index(999),
                    note: None,
                },
                (pdf.1, pdf.2),
            );
            assert!(added);
            assert_eq!(
                updated.len(),
                MAX_BOOKMARKS + 2,
                "o toggle não corta: quem corta é a escrita, depois da poda"
            );
            save_bookmarks(&updated).unwrap();

            let back = read_bookmarks().unwrap();
            assert_eq!(back.len(), MAX_BOOKMARKS);
            assert_eq!(back[0].bookmark.page, PageNo::from_index(999));
            assert_eq!(back[1].bookmark.page, PageNo::from_index(0));
            assert!(
                back.iter()
                    .any(|e| e.bookmark.page == PageNo::from_index((MAX_BOOKMARKS - 2) as u32)),
                "o vivo mais antigo ainda fica"
            );
            assert!(
                !back
                    .iter()
                    .any(|e| e.bookmark.page == PageNo::from_index((MAX_BOOKMARKS - 1) as u32)),
                "o teto derruba um vivo só, não dois"
            );
            assert!(
                !back
                    .iter()
                    .any(|e| e.bookmark.page == PageNo::from_index(899)),
                "a linha morta saiu na poda"
            );
        });
        let _ = std::fs::remove_file(&store);
        let _ = std::fs::remove_file(&pdf.0);
    }

    /// `stat` que falha não é prova de que o arquivo mudou: disco externo
    /// desmontado ou arquivo travado não podem apagar o marcador do usuário.
    #[test]
    fn save_keeps_rows_whose_file_cannot_be_read() {
        let store = temp_bookmarks("unreadable");
        let _ = std::fs::remove_file(&store);
        let live = temp_pdf("unreadable-live");
        let offline = std::env::temp_dir().join(format!(
            "tsuro-bookmarks-gone-{}-offline.pdf",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&offline);
        with_bookmarks_path(store.clone(), || {
            let entries = vec![
                entry_on(&live, 1, None),
                entry(&offline.to_string_lossy(), 2, None),
            ];
            save_bookmarks(&entries).unwrap();
            let back = read_bookmarks().unwrap();
            assert_eq!(back.len(), 2, "linha de arquivo ilegível é preservada");
            assert_eq!(back[1].bookmark.page, PageNo::from_index(2));
        });
        let _ = std::fs::remove_file(&store);
        let _ = std::fs::remove_file(&live.0);
    }

    /// Linha de identidade desconhecida não pode empurrar marcador vivo para
    /// fora do teto: com os arquivos de volta, as que conferem ficam e a que
    /// não respondeu cede a vaga.
    #[test]
    fn cap_gives_slots_to_verified_rows_before_unreadable_ones() {
        let store = temp_bookmarks("cap-unknown");
        let _ = std::fs::remove_file(&store);
        let pdf = temp_pdf("cap-unknown");
        let unknown_a = entry("/doc/offline-a.pdf", 700, Some("offline A"));
        let unknown_b = entry("/doc/offline-b.pdf", 701, Some("offline B"));

        with_bookmarks_path(store.clone(), || {
            let mut seeded = vec![unknown_a.clone(), unknown_b.clone()];
            seeded.extend((0..(MAX_BOOKMARKS - 2)).map(|page| entry_on(&pdf, page as u32, None)));
            let body: String = seeded
                .iter()
                .map(|e| format!("{}\n", encode_entry(e)))
                .collect();
            std::fs::write(&store, body).unwrap();

            let (updated, added) = toggle_bookmark(
                read_bookmarks().unwrap(),
                pdf.0.clone(),
                Bookmark {
                    page: PageNo::from_index(999),
                    note: None,
                },
                (pdf.1, pdf.2),
            );
            assert!(added);
            save_bookmarks(&updated).unwrap();

            let back = read_bookmarks().unwrap();
            assert_eq!(back.len(), MAX_BOOKMARKS);
            assert_eq!(back[0].bookmark.page, PageNo::from_index(999));
            assert_eq!(
                back.iter().filter(|e| e.path == pdf.0).count(),
                MAX_BOOKMARKS - 1,
                "nenhum marcador vivo cai: a desconhecida cede a vaga"
            );
            assert_eq!(
                back.iter().filter(|e| e.path != pdf.0).count(),
                1,
                "só uma linha desconhecida ocupa vaga: {back:?}"
            );
        });
        let _ = std::fs::remove_file(&store);
        let _ = std::fs::remove_file(&pdf.0);
    }

    /// O caso do report TSUA-18: um toggle numa página que só tem linha de
    /// identidade morta deixava duas linhas para a mesma página, e a morta
    /// ocupava um dos 50 slots para sempre. A escrita poda o que não confere.
    #[test]
    fn save_drops_dead_rows_so_one_line_per_page_survives() {
        let store = temp_bookmarks("dead-rows");
        let _ = std::fs::remove_file(&store);
        let dead_doc = temp_pdf("dead-rows-dead");
        let other_dead = temp_pdf("dead-rows-other");
        let live = temp_pdf("dead-rows-live");
        let mut stale_line = entry_on(&dead_doc, 3, None);
        stale_line.mtime = dead_doc.2 + 1;
        let mut stale_line_other = entry_on(&other_dead, 9, Some("antigo"));
        stale_line_other.size = other_dead.1 + 1;
        let live_line = entry_on(&live, 1, Some("vivo"));

        with_bookmarks_path(store.clone(), || {
            let seeded = [
                stale_line.clone(),
                stale_line_other.clone(),
                live_line.clone(),
            ]
            .iter()
            .map(encode_entry)
            .collect::<Vec<_>>()
            .join("\n");
            std::fs::write(&store, format!("{seeded}\n")).unwrap();
            assert_eq!(read_bookmarks().unwrap().len(), 3, "as linhas mortas leem");

            let (updated, added) = toggle_bookmark(
                read_bookmarks().unwrap(),
                dead_doc.0.clone(),
                Bookmark {
                    page: PageNo::from_index(3),
                    note: None,
                },
                (dead_doc.1, dead_doc.2),
            );
            assert!(added, "linha morta não é o marcador desta página");
            save_bookmarks(&updated).unwrap();

            let back = read_bookmarks().unwrap();
            assert_eq!(back.len(), 2, "só o vivo e o novo sobrevivem: {back:?}");
            assert_eq!(
                back.iter().filter(|e| e.path == dead_doc.0).count(),
                1,
                "uma linha por página, sem duplicata"
            );
            assert_eq!(back[0].path, dead_doc.0);
            assert_eq!(back[0].size, dead_doc.1, "a linha nova é a viva");
            assert!(
                !back.iter().any(|e| e.path == other_dead.0),
                "linha morta de outro documento também sai"
            );
        });
        let _ = std::fs::remove_file(&store);
        for pdf in [&dead_doc, &other_dead, &live] {
            let _ = std::fs::remove_file(&pdf.0);
        }
    }

    #[test]
    fn stale_identity_is_rejected() {
        let entries = vec![entry("/doc/stale.pdf", 2, Some("Velho"))];
        // Identidade diferente → não encontra.
        assert!(find_bookmarks(&entries, Path::new("/doc/stale.pdf")).is_empty());
    }

    #[test]
    fn escape_note_roundtrip() {
        let store = temp_bookmarks("escape-note");
        let _ = std::fs::remove_file(&store);
        let pdf = temp_pdf("escape-note");
        let note = "nota\tcom\ttabs\ne\nquebras\\e\\barras";
        with_bookmarks_path(store.clone(), || {
            let entries = vec![BookmarkEntry {
                path: pdf.0.clone(),
                size: pdf.1,
                mtime: pdf.2,
                bookmark: Bookmark {
                    page: PageNo::from_index(1),
                    note: Some(note.to_string()),
                },
            }];
            save_bookmarks(&entries).unwrap();
            let back = read_bookmarks().unwrap();
            assert_eq!(back.len(), 1, "a linha viva sobrevive à escrita");
            assert_eq!(back[0].bookmark.note.as_deref(), Some(note));
            assert_eq!(back[0].path, pdf.0);
        });
        let _ = std::fs::remove_file(&store);
        let _ = std::fs::remove_file(&pdf.0);

        // Caminho com tab e quebra de linha não existe como arquivo em disco
        // (Windows recusa os dois), então essa parte fica no codec.
        let entry = BookmarkEntry {
            path: PathBuf::from("/doc/tab\tnl\nslash\\.pdf"),
            size: 50,
            mtime: 60,
            bookmark: Bookmark {
                page: PageNo::from_index(1),
                note: None,
            },
        };
        let back = decode_entry(&encode_entry(&entry)).expect("linha própria decodifica");
        assert_eq!(back.path, entry.path);
    }

    #[test]
    fn save_bookmarks_leaves_no_tmp() {
        let path = temp_bookmarks("no-tmp");
        let _ = std::fs::remove_file(&path);
        let pdf = temp_pdf("no-tmp");
        with_bookmarks_path(path.clone(), || {
            save_bookmarks(&[entry_on(&pdf, 1, None)]).unwrap();
            assert_eq!(read_bookmarks().unwrap().len(), 1);
            let tmp = path.with_file_name(format!(
                "{}.tmp",
                path.file_name().unwrap().to_string_lossy()
            ));
            assert!(!tmp.exists());
        });
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_file(&pdf.0);
    }

    #[test]
    fn read_error_is_not_an_empty_store() {
        let path = temp_bookmarks("dir");
        let _ = std::fs::remove_file(&path);
        std::fs::create_dir_all(&path).unwrap();
        with_bookmarks_path(path.clone(), || {
            assert!(read_bookmarks().is_err(), "diretório não é lista vazia");
        });
        let _ = std::fs::remove_dir(&path);
    }

    #[test]
    fn stale_entry_does_not_block_a_new_toggle() {
        let stale = entry("/doc/a.pdf", 3, None);
        let (result, added) = toggle_bookmark(
            vec![stale.clone()],
            PathBuf::from("/doc/a.pdf"),
            Bookmark {
                page: PageNo::from_index(3),
                note: None,
            },
            (999, 888),
        );
        assert!(added, "identidade antiga não é o marcador desta página");
        assert_eq!(result.len(), 2);
        assert_eq!(result[0].size, 999);
        assert_eq!(result[1], stale);
    }
}
