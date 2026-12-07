//! A learned tool's script can use a value again after handing it to a host function.
//! Real models write `host_workspace_write(path, out)` and then name `path` in the answer.

use ergon_rs::tool_builder::{verify_and_test_tool, ToolTestCase};

#[test]
fn a_value_given_to_a_host_function_is_still_there_afterwards() {
    let root = std::env::temp_dir().join(format!("ergon-values-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let source = r#"pub fn main(slip_file, out_path) {
    let spec = `{"path": "${slip_file}"}`;
    let found = host_query_table(spec);
    let rows = host_parse_csv(found);
    let out = `po\n${rows[1][0]}\n`;
    host_workspace_write(out_path, out);
    let again = host_workspace_read(out_path);
    host_workspace_list(slip_file);
    `Wrote ${out_path} from ${slip_file} (${spec.len()} ${found.len()})\n${out}${again}`
}"#;
    let case = ToolTestCase {
        name: "one line".into(),
        setup_files: [("slip.csv".to_string(), "PO,Item\nPO-1,Chair\n".to_string())].into(),
        args: vec!["slip.csv".into(), "rows.csv".into()],
        expect_ok: true,
        expect_output_contains: Some("Wrote rows.csv from slip.csv".into()),
        expect_files: [("rows.csv".to_string(), "po\nPO-1\n".to_string())].into(),
    };
    let report = verify_and_test_tool(&root, &["slip_file".to_string(), "out_path".to_string()], source, &[case]).unwrap();
    assert!(report.all_passed, "{:?}", report.cases);
    let _ = std::fs::remove_dir_all(&root);
}
