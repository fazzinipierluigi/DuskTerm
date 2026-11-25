//! `DuskTerm` search-web module: searches the selected text in the browser, as the community
//! plugin `tabby-search-in-browser`. The app reads the selection and opens the page.

use dt_module_api::{
    Activation, ActiveModule, CommandDecl, CommandOutcome, Module, ModuleContext, ModuleManifest,
};

/// Searches the selection of the focused pane.
pub const SEARCH: &str = "search-web.search";

/// The search page when `[module_settings.search-web] url` is not set; `%s` is the query.
pub const DEFAULT_URL: &str = "https://www.google.com/search?q=%s";

static MANIFEST: ModuleManifest = ModuleManifest {
    id: "search-web",
    name: "Search the web",
    description: "Search the selected text in the browser",
    depends_on: &[],
    activation: &[Activation::OnCommand(SEARCH)],
    commands: &[CommandDecl {
        id: SEARCH,
        title: "Search the selection on the web",
    }],
    default_enabled: true,
    estimated_kib: 8,
};

pub static MODULE: SearchWeb = SearchWeb;

pub struct SearchWeb;

struct Active;

impl Module for SearchWeb {
    fn manifest(&self) -> &ModuleManifest {
        &MANIFEST
    }

    fn activate(&self, _: &mut ModuleContext) -> Result<Box<dyn ActiveModule>, String> {
        Ok(Box::new(Active))
    }
}

impl ActiveModule for Active {
    fn run_command(&mut self, _: &str, _: &mut ModuleContext) -> Result<CommandOutcome, String> {
        Ok(CommandOutcome::None)
    }
}

/// The page for `query`: `template` with `%s` replaced by the percent-encoded query.
#[must_use]
pub fn search_url(template: &str, query: &str) -> String {
    let mut encoded = String::with_capacity(query.len() * 3);
    for byte in query.trim().bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            encoded.push(char::from(byte));
        } else if byte == b' ' {
            encoded.push('+');
        } else {
            const HEX: &[u8; 16] = b"0123456789ABCDEF";
            encoded.push('%');
            encoded.push(char::from(HEX[usize::from(byte >> 4)]));
            encoded.push(char::from(HEX[usize::from(byte & 0xf)]));
        }
    }
    template.replace("%s", &encoded)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn query_is_encoded() {
        assert_eq!(
            search_url(DEFAULT_URL, " error: E0277 & co "),
            "https://www.google.com/search?q=error%3A+E0277+%26+co"
        );
        assert_eq!(
            search_url("https://duckduckgo.com/?q=%s", "è"),
            "https://duckduckgo.com/?q=%C3%A8"
        );
    }
}
