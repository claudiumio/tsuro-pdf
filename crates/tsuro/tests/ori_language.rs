//! A gramática Ori cobrada no arquivo, não no gerador.
//!
//! `scripts/icons/gen.ts` desenha; este teste lê o que foi para o repositório e
//! recusa qualquer desvio das regras de `docs/design/02-origami-icons.md`:
//! grade 16, planos fechados, três tons, uma dobra e margem de 1 unidade.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

const TONES: [&str; 2] = ["0.78", "0.56"];

fn ori_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("assets/icons/ori")
}

/// Linhas do catálogo sem comentário: nome, categoria, estado.
fn catalog() -> Vec<(String, String, String)> {
    let raw = std::fs::read_to_string(ori_dir().join("catalog.tsv")).expect("catalog.tsv");
    raw.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| {
            let mut it = l.split_whitespace();
            let name = it.next().expect("nome").to_owned();
            let category = it.next().expect("categoria").to_owned();
            let status = it.next().expect("estado").to_owned();
            (name, category, status)
        })
        .collect()
}

fn icons() -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = std::fs::read_dir(ori_dir())
        .expect("assets/icons/ori")
        .filter_map(|entry| {
            let path = entry.ok()?.path();
            if path.extension()? != "svg" {
                return None;
            }
            let name = path.file_stem()?.to_string_lossy().into_owned();
            Some((name, std::fs::read_to_string(&path).ok()?))
        })
        .collect();
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn attr<'a>(svg: &'a str, key: &str) -> Option<&'a str> {
    let at = svg.find(&format!("{key}=\""))? + key.len() + 2;
    let rest = &svg[at..];
    Some(&rest[..rest.find('"')?])
}

/// Números de um `d`, em pares (x, y).
fn points(d: &str) -> Vec<(f32, f32)> {
    let nums: Vec<f32> = d
        .split(['M', 'L', 'Z', ' '])
        .filter(|t| !t.is_empty())
        .filter_map(|t| t.parse().ok())
        .collect();
    assert_eq!(nums.len() % 2, 0, "d ímpar: {d}");
    nums.chunks(2).map(|p| (p[0], p[1])).collect()
}

#[test]
fn catalog_and_directory_agree() {
    let entries = catalog();
    let names: BTreeSet<&str> = entries.iter().map(|(n, _, _)| n.as_str()).collect();
    assert_eq!(names.len(), entries.len(), "nome repetido no catálogo");

    for (name, _, _) in &entries {
        assert!(
            name.chars()
                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'),
            "{name}: fora do kebab-case"
        );
    }

    let files: BTreeSet<String> = icons().into_iter().map(|(n, _)| n).collect();
    for name in &files {
        assert!(
            names.contains(name.as_str()),
            "{name}.svg sem linha no catálogo"
        );
    }
    for (name, _, status) in &entries {
        assert_eq!(
            status == "drawn",
            files.contains(name),
            "{name}: catálogo diz \"{status}\" e arquivo {}",
            if files.contains(name) {
                "existe"
            } else {
                "não existe"
            }
        );
    }
    assert!(
        files.len() >= 24,
        "esperava um lote cheio, achei {}",
        files.len()
    );
}

#[test]
fn every_icon_is_a_sixteen_grid_of_closed_planes() {
    for (name, svg) in icons() {
        assert_eq!(attr(&svg, "viewBox"), Some("0 0 16 16"), "{name}: viewBox");
        assert_eq!(attr(&svg, "width"), Some("16"), "{name}: width");
        assert_eq!(attr(&svg, "height"), Some("16"), "{name}: height");
        assert_eq!(attr(&svg, "fill"), Some("currentColor"), "{name}: fill");
        for forbidden in [
            "stroke",
            "transform",
            "<circle",
            "<rect",
            "<line",
            "<polyline",
            "<ellipse",
            "<text",
            "<g ",
            "url(",
            "rgba(",
            "Gradient",
            "#",
        ] {
            assert!(
                !svg.contains(forbidden),
                "{name}: usa {forbidden}, que a gramática não permite"
            );
        }

        let paths: Vec<&str> = svg
            .split("<path")
            .skip(1)
            .map(|p| &p[..p.find("/>").expect("path fechado")])
            .collect();
        assert!(!paths.is_empty(), "{name}: nenhum plano");
        assert!(
            paths.len() <= 6,
            "{name}: {} planos é demais para 16 px",
            paths.len()
        );

        let mut opaque = 0;
        let mut shaded = 0;
        for path in &paths {
            let d = attr(path, "d").unwrap_or_else(|| panic!("{name}: path sem d"));
            assert!(d.ends_with('Z'), "{name}: plano aberto ({d})");
            assert!(points(d).len() >= 3, "{name}: plano com menos de 3 pontos");
            match attr(path, "opacity") {
                None => opaque += 1,
                Some(tone) => {
                    assert!(TONES.contains(&tone), "{name}: tom {tone} fora da escala");
                    shaded += 1;
                }
            }
        }
        assert!(opaque >= 1, "{name}: nenhum plano iluminado");
        assert!(
            shaded >= 1,
            "{name}: sem dobra, é um glifo e não um origami"
        );
    }
}

#[test]
fn every_icon_keeps_the_optical_field() {
    for (name, svg) in icons() {
        let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
        for path in svg.split("<path").skip(1) {
            let d = &path[..path.find("/>").expect("path fechado")];
            for (x, y) in points(attr(d, "d").expect("d")) {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
        }
        assert!(
            x0 >= 1.0 && y0 >= 1.0 && x1 <= 15.0 && y1 <= 15.0,
            "{name}: tinta em {x0:.2},{y0:.2}–{x1:.2},{y1:.2}, fora da margem de 1"
        );
        let field = ((x1 - x0).powi(2) + (y1 - y0).powi(2)).sqrt();
        assert!(
            (10.0..=19.0).contains(&field),
            "{name}: campo óptico de {field:.1} sai da faixa 10–19"
        );
    }
}
