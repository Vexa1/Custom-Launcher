//! `roblox-player:` handoff.
//!
//! The launcher already builds and launches the authenticated URI. This module owns the two
//! pieces that were platform-incomplete: finding a URI in an argument that may be wrapped in
//! quotes, and making CREBLOX the macOS handler when the user asks for it. Windows registration
//! stays in `roblox_process::register`, which already backs up and restores the old command.

/// Largest accepted URI. Roblox's own launcher URIs are well under this; the limit keeps a
/// hostile clipboard/arg value from becoming an unbounded command line.
const MAX_URI_LEN: usize = 32_768;

/// Extract the first `roblox-player:` URI from an argument or pasted line.
///
/// The value may be a bare URI, a quoted URI, or a sentence containing one. A URI ends at
/// whitespace, a quote, or a control character. Returns `None` for anything that is not a
/// player URI, so a `roblox-studio:` or website link can never be mistaken for one.
pub fn extract_player_uri(input: &str) -> Option<String> {
    let start = input.find("roblox-player:")?;
    let tail = &input[start..];
    let end = tail
        .char_indices()
        .find_map(|(i, c)| {
            (c.is_whitespace() || c == '"' || c == '\'' || c.is_control()).then_some(i)
        })
        .unwrap_or(tail.len());
    let uri = tail[..end].trim();
    if uri.len() < "roblox-player:".len() + 1 || uri.len() > MAX_URI_LEN {
        return None;
    }
    if uri.chars().any(char::is_control) {
        return None;
    }
    Some(uri.to_string())
}

/// Whether the default handler is currently this app. Used by the settings card.
#[cfg(target_os = "macos")]
pub fn mac_handler_status() -> String {
    match mac::current_handler() {
        Some(handler) if handler == mac::APP_BUNDLE_ID => "creblox (this app)".to_string(),
        Some(handler) if handler.eq_ignore_ascii_case("com.roblox.RobloxPlayer") => {
            "Roblox app (macOS default)".to_string()
        }
        Some(handler) if !handler.is_empty() => format!("{handler} (macOS default)"),
        _ => "Not registered".to_string(),
    }
}

/// Make CREBLOX the `roblox-player:` handler on macOS, remembering the previous handler.
#[cfg(target_os = "macos")]
pub fn mac_register() -> Result<String, String> {
    let current = mac::current_handler().unwrap_or_default();
    if current == mac::APP_BUNDLE_ID {
        return Ok("Already registered".to_string());
    }
    if !current.is_empty() {
        let path = crate::auth::data_dir().join("original_roblox_handler.txt");
        std::fs::write(&path, &current)
            .map_err(|e| format!("Could not back up the handler: {e}"))?;
    }
    mac::set_handler(mac::APP_BUNDLE_ID)?;
    Ok("The launcher now opens roblox-player links".to_string())
}

/// Restore the handler that was active before [`mac_register`].
#[cfg(target_os = "macos")]
pub fn mac_restore() -> Result<String, String> {
    let path = crate::auth::data_dir().join("original_roblox_handler.txt");
    let original = std::fs::read_to_string(&path)
        .map_err(|_| "No backup found. Use Roblox's installer to restore links.".to_string())?;
    let original = original.trim();
    if original.is_empty() {
        return Err(
            "The saved handler is empty; run Roblox's installer to restore links".to_string(),
        );
    }
    mac::set_handler(original)?;
    Ok("Original roblox-player handler restored".to_string())
}

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::{c_char, c_void};

    pub const APP_BUNDLE_ID: &str = "com.creblox.app";
    const UTF8: u32 = 0x0800_0100;

    type CFStringRef = *const c_void;
    type CFAllocatorRef = *const c_void;
    type OSStatus = i32;

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        static kCFAllocatorDefault: CFAllocatorRef;
        fn CFStringCreateWithCString(
            alloc: CFAllocatorRef,
            c_str: *const c_char,
            encoding: u32,
        ) -> CFStringRef;
        fn CFStringGetCString(
            string: CFStringRef,
            buffer: *mut c_char,
            buffer_size: isize,
            encoding: u32,
        ) -> u8;
        fn CFStringGetLength(string: CFStringRef) -> isize;
        fn CFStringGetMaximumSizeForEncoding(length: isize, encoding: u32) -> isize;
        fn CFRelease(cf: *const c_void);
    }

    #[link(name = "CoreServices", kind = "framework")]
    unsafe extern "C" {
        fn LSSetDefaultHandlerForURLScheme(scheme: CFStringRef, handler: CFStringRef) -> OSStatus;
        fn LSCopyDefaultHandlerForURLScheme(scheme: CFStringRef) -> CFStringRef;
    }

    fn cfstring(value: &str) -> Option<CFStringRef> {
        let c = std::ffi::CString::new(value).ok()?;
        let s = unsafe { CFStringCreateWithCString(kCFAllocatorDefault, c.as_ptr(), UTF8) };
        (!s.is_null()).then_some(s)
    }

    fn from_cfstring(value: CFStringRef) -> Option<String> {
        if value.is_null() {
            return None;
        }
        let len = unsafe { CFStringGetLength(value) };
        let cap = unsafe { CFStringGetMaximumSizeForEncoding(len, UTF8) } + 1;
        if cap <= 0 {
            return None;
        }
        let mut buf = vec![0u8; cap as usize];
        let ok = unsafe { CFStringGetCString(value, buf.as_mut_ptr() as *mut c_char, cap, UTF8) };
        if ok == 0 {
            return None;
        }
        let end = buf.iter().position(|b| *b == 0).unwrap_or(buf.len());
        String::from_utf8(buf[..end].to_vec()).ok()
    }

    pub fn current_handler() -> Option<String> {
        let scheme = cfstring("roblox-player")?;
        let handler = unsafe { LSCopyDefaultHandlerForURLScheme(scheme) };
        unsafe { CFRelease(scheme) };
        let out = from_cfstring(handler);
        if !handler.is_null() {
            unsafe { CFRelease(handler) };
        }
        out
    }

    pub fn set_handler(bundle_id: &str) -> Result<(), String> {
        let scheme = cfstring("roblox-player").ok_or("Could not create the URL scheme")?;
        let handler = cfstring(bundle_id).ok_or("Could not create the handler name")?;
        let status = unsafe { LSSetDefaultHandlerForURLScheme(scheme, handler) };
        unsafe {
            CFRelease(scheme);
            CFRelease(handler);
        }
        if status == 0 {
            Ok(())
        } else {
            Err(format!(
                "LaunchServices refused the handler (status {status}). Run CREBLOX from its .app bundle."
            ))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::extract_player_uri;

    #[test]
    fn extracts_bare_quoted_and_embedded_player_uris() {
        assert_eq!(
            extract_player_uri("roblox-player:1+launchmode:play+gameinfo:abc"),
            Some("roblox-player:1+launchmode:play+gameinfo:abc".to_string())
        );
        assert_eq!(
            extract_player_uri(r#""roblox-player:1+launchmode:play+gameinfo:abc" --flag"#),
            Some("roblox-player:1+launchmode:play+gameinfo:abc".to_string())
        );
        assert_eq!(
            extract_player_uri("Open this: roblox-player:1+launchmode:play done"),
            Some("roblox-player:1+launchmode:play".to_string())
        );
    }

    #[test]
    fn rejects_other_schemes_empty_and_control_text() {
        assert_eq!(extract_player_uri("spawn roblox-player:"), None);
        assert_eq!(extract_player_uri("roblox-studio:1+launchmode:edit"), None);
        assert_eq!(
            extract_player_uri("roblox-player:1+\nlaunchmode:play"),
            Some("roblox-player:1+".to_string())
        );
    }
}
