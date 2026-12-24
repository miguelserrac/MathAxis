//! Todos los ejemplos se abren, son válidos y vuelven a guardarse igual.

use mathaxis_core::{examples, project, Lang, Model};

#[test]
fn every_example_is_valid() {
    assert_eq!(examples::ALL.len(), 42);
    for e in examples::ALL {
        let doc = e.document(Lang::Es);
        assert!(!doc.expressions.is_empty(), "{}", e.id);
        let en = e.document(Lang::En);
        assert_ne!(en.expressions, doc.expressions, "{}: sin nota", e.id);
        let m = Model::build(&doc);
        for (r, x) in m.rows.iter().zip(&doc.expressions) {
            assert!(r.error.is_none(), "{}: {} {:?}", e.id, x.input, r.error);
            assert!(
                r.missing.is_empty(),
                "{}: {} {:?}",
                e.id,
                x.input,
                r.missing
            );
        }
        let again = project::from_json(&project::to_json(&doc)).unwrap();
        assert_eq!(again, doc, "{}", e.id);
    }
    assert!(examples::find("helice").is_some());
}

/// Los trece ejemplos tal como los guardaba la versión 0.1.0.
#[test]
fn projects_of_the_first_version_still_open() {
    use mathaxis_core::document::{Bounds, SpaceMode};
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/v0.1.0");
    let mut n = 0;
    for f in std::fs::read_dir(dir).unwrap() {
        let path = f.unwrap().path();
        let doc = project::load(&path).unwrap();
        // Quien no tocó la caja pasa al espacio abierto; quien sí, la conserva.
        let open = doc.view.bounds == Bounds::default();
        let want = if open {
            SpaceMode::Open
        } else {
            SpaceMode::Box
        };
        assert_eq!(doc.view.space, want, "{path:?}");
        let id = path.file_stem().unwrap().to_str().unwrap();
        let now = examples::find(id).unwrap().document(Lang::Es);
        let m = Model::build(&doc);
        assert!(m.rows.iter().all(|r| r.error.is_none()), "{path:?}");
        assert_eq!(doc.parameters, now.parameters, "{path:?}");
        // Se vuelve a guardar con el esquema nuevo sin perder nada.
        let json = project::to_json(&doc);
        assert!(json.contains("\"schema_version\": 2"));
        assert_eq!(project::from_json(&json).unwrap(), doc);
        n += 1;
    }
    assert_eq!(n, 13);
}
