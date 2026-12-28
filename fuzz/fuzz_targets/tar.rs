#![no_main]
libfuzzer_sys::fuzz_target!(|data: &[u8]| rustyrar_fuzz::exercise(data, "tar.gz"));
