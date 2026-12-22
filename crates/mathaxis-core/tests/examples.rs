//! Todos los ejemplos se abren, son válidos y vuelven a guardarse igual.

use mathaxis_core::{examples, project, Model};

#[test]
fn every_example_is_valid() {
    assert_eq!(examples::ALL.len(), 13);
    for e in examples::ALL {
        let doc = e.document();
        assert!(!doc.expressions.is_empty(), "{}", e.id);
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
