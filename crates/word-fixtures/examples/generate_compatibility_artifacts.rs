use std::{
    env, fs,
    path::{Path, PathBuf},
};
use word_core::Document;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let output_dir = env::args_os()
        .nth(1)
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("target/compatibility"));
    fs::create_dir_all(&output_dir)?;

    let document = word_fixtures::compatibility_sample();
    let base = output_dir.join("900word-compatibility-sample");
    write_document_artifacts(&base, &document)?;
    fs::write(
        base.with_extension("txt"),
        word_export::export_txt(&document)?,
    )?;
    fs::write(
        output_dir.join("900word-compatibility-sample.print.html"),
        word_export::export_print_html(&document)?,
    )?;
    fs::write(
        base.with_extension("pdf"),
        word_export::export_basic_pdf(&document)?,
    )?;

    write_document_artifacts(
        &output_dir.join("900word-visual-sample"),
        &word_fixtures::visual_sample(),
    )?;

    write_document_packages(
        &output_dir.join("900word-writer-fidelity-sample"),
        &word_fixtures::writer_fidelity_sample(),
    )?;
    write_document_packages(
        &output_dir.join("900word-review-fidelity-sample"),
        &word_fixtures::review_fidelity_sample(),
    )?;
    fs::write(
        output_dir.join("900word-curated-sample.odt"),
        word_odf::write_odt_bytes(&word_fixtures::curated_review_sample())?,
    )?;

    let multipage = word_fixtures::multipage_sample();
    let multipage_base = output_dir.join("900word-multipage-sample");
    write_document_packages(&multipage_base, &multipage)?;
    fs::write(
        multipage_base.with_extension("pdf"),
        word_export::export_basic_pdf(&multipage)?,
    )?;

    fs::write(output_dir.join("README.md"), compatibility_readme())?;

    println!("Generated compatibility artifacts.");
    Ok(())
}

fn write_document_artifacts(
    base: &Path,
    document: &Document,
) -> Result<(), Box<dyn std::error::Error>> {
    write_document_packages(base, document)?;
    fs::write(
        base.with_extension("html"),
        word_export::export_html(document)?,
    )?;
    Ok(())
}

fn write_document_packages(
    base: &Path,
    document: &Document,
) -> Result<(), Box<dyn std::error::Error>> {
    fs::write(
        base.with_extension("odt"),
        word_odf::write_odt_bytes(document)?,
    )?;
    fs::write(
        base.with_extension("docx"),
        word_docx::write_docx_bytes(document)?,
    )?;
    Ok(())
}

fn compatibility_readme() -> &'static str {
    "# 900Word Compatibility Artifacts\n\n\
Generated placeholder files for manual compatibility testing.\n\n\
The review sample has heading-derived contents and pending insertions and deletions. The curated ODT uses the same report with a custom contents title, entry labels, order, and levels.\n\n\
After saving the curated sample in Writer, set `WRITER_CURATED_ODT_COPY` to the saved file and run `cargo test --locked -p word-fixtures --test review_fidelity generated_writer_odt_retains_curated_contents -- --ignored`.\n\n\
Do not commit these files. Do not edit them to include real user, customer, school, NGO, legal, medical, financial, or personal content.\n\n\
Use docs/COMPATIBILITY_TESTING.md for the manual matrix and evidence template.\n"
}
