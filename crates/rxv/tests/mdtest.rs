//! Markdown fixture tests: each `resources/mdtest/*.md` file is one libtest case whose
//! sections run `rxv` offline and compare the output.

use std::path::Path;

fn rxv(path: &Path) -> datatest_stable::Result<()> {
    mdtest::run_file(
        path,
        &mdtest::Config {
            program: "rxv",
            bin: Path::new(env!("CARGO_BIN_EXE_rxv")),
        },
    )
}

datatest_stable::harness! {
    { test = rxv, root = "resources/mdtest", pattern = r"\.md$" },
}
