//! Gera a tabela de bytes dos ícones Ori a partir de `assets/icons/ori/*.svg`.
//!
//! O crate embute os SVGs com `include_bytes!`, e uma tabela escrita à mão
//! divergia do diretório a cada ícone novo. Aqui o diretório é a única fonte:
//! todo `.svg` vira uma linha da tabela, sem lista paralela para manter.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

fn main() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/icons/ori");
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("ler {}: {e}", dir.display()))
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            if path.extension()? != "svg" {
                return None;
            }
            Some(path.file_stem()?.to_string_lossy().into_owned())
        })
        .collect();
    names.sort();

    let mut arms = String::new();
    for name in &names {
        let path = dir.join(format!("{name}.svg"));
        let path = path.to_string_lossy().replace('\\', "/");
        writeln!(arms, "        {name:?} => Some(include_bytes!({path:?})),").expect("tabela");
    }

    let code = format!(
        "/// Bytes do SVG de `name`, embutidos na compilação.\n\
         pub fn ori_bytes(name: &str) -> Option<&'static [u8]> {{\n\
         \x20   match name {{\n\
         {arms}\
         \x20       _ => None,\n\
         \x20   }}\n\
         }}\n"
    );
    let out = PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR")).join("ori_icons.rs");
    std::fs::write(&out, code).unwrap_or_else(|e| panic!("escrever {}: {e}", out.display()));

    println!("cargo:rerun-if-changed=assets/icons/ori");
    println!("cargo:rerun-if-changed=build.rs");
}
