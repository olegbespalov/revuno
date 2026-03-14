use anyhow::{Context, Result};

pub fn copy_to_clipboard(text: &str) -> Result<()> {
    let mut clipboard = arboard::Clipboard::new().context("Clipboard is unavailable")?;
    clipboard
        .set_text(text.to_string())
        .context("Failed to copy text to clipboard")?;
    Ok(())
}
