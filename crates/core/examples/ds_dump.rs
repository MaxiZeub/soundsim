fn main() {
    let p = std::path::PathBuf::from(std::env::args().nth(1).unwrap());
    let t = soundsim_core::pdfread::read_pdf(&p, &std::env::temp_dir().join("ss-dump")).unwrap();
    let e = soundsim_core::datasheet::extract_words(&t.words);
    println!("ocr={} words={}", t.ocr, t.words.len());
    println!("{:#?}", e.driver);
    println!("{}", serde_json::to_string_pretty(&e.found).unwrap_or_default());
    println!("missing {:?}", e.missing);
}
