//! Scanned documents. Without the add-on this checks the plain answers; with
//! `ERGON_OCR_TEST_DIR=<data>/ocr` (see scripts/install-ocr.sh) it reads the
//! fixture scan with the real model, which takes about a minute.

use ergon_rs::{auth::Role, import::import_records, ocr, Config};
use serde_json::{json, Value};

// One test: the add-on folder is a process-wide setting.
#[test]
fn scans_are_read_when_the_add_on_is_there_and_say_so_when_it_is_not() {
    let root = std::env::temp_dir().join(format!("ergon-read-scans-{}", std::process::id()));
    let cfg = Config { data_dir: root.clone(), workspace_dir: root.join("workspace"), memory_path: root.join("memory.md"),
        model_base_url: String::new(), model_id: String::new(), api_key: None };
    std::fs::create_dir_all(&cfg.workspace_dir).unwrap();
    for name in ["scanned-invoice.pdf", "scanned-invoice.jpg"] {
        std::fs::copy(format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR")), cfg.workspace_dir.join(name)).unwrap();
    }
    let pdf = cfg.workspace_dir.join("scanned-invoice.pdf");
    let import = |args: Value| import_records(&cfg, &root, Role::Admin, "admin", &args);

    std::env::set_var("ERGON_OCR_DIR", root.join("no-add-on"));
    assert!(ocr::ocr_pdf_pages(&pdf).unwrap_err().contains("not installed"));
    assert!(ocr::view(&pdf, "scanned-invoice.pdf").unwrap().unwrap_err().contains("not installed"));
    // The import still works: the page is kept as a row saying it could not be read.
    assert!(import(json!({ "source": "scan", "file": "scanned-invoice.pdf" })).unwrap().contains("\"rows\":1"));
    assert!(import(json!({ "source": "lines", "file": "scanned-invoice.pdf", "sheet": "table" })).unwrap_err().contains("not installed"));

    if let Some(dir) = std::env::var_os("ERGON_OCR_TEST_DIR") {
        std::env::set_var("ERGON_OCR_DIR", dir);
        let pages = ocr::ocr_pdf_pages(&pdf).unwrap();
        assert!(pages[0].contains("HS-20931") && pages[0].contains("NG-100 | Nitrile gloves, box | 12 | 8.75 | 105.00"), "{}", pages[0]);
        let out = import(json!({ "source": "lines", "file": "scanned-invoice.pdf", "sheet": "table" })).unwrap();
        assert!(out.contains("\"rows\":4") && out.contains("Unit price"), "{out}");
        let seen = ocr::view(&cfg.workspace_dir.join("scanned-invoice.jpg"), "scanned-invoice.jpg").unwrap().unwrap();
        assert!(seen.contains("TOTAL DUE: 504.08"), "{seen}");
    }
    let _ = std::fs::remove_dir_all(&root);
}
