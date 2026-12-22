use std::{env, io};

fn main() -> io::Result<()> {
    // Only run when targeting Windows
    if env::var_os("CARGO_CFG_WINDOWS").is_some() {
        winresource::WindowsResource::new()
            .set_icon("assets/icon.ico")
            .compile()?;
    }
    Ok(())
}