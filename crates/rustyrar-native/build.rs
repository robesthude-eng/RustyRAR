fn main() {
    println!("cargo:rerun-if-changed=../../assets/icons/icon.ico");
    // Embeds the icon into rustyrar-desktop.exe, so shortcuts, the taskbar and
    // Explorer show the logo. A failure stops the build instead of being silent.
    #[cfg(windows)]
    {
        winresource::WindowsResource::new()
            .set_icon("../../assets/icons/icon.ico")
            .compile()
            .expect("failed to embed the application icon");
    }
}
