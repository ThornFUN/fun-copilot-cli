//! macOS native Simplified Chinese Pinyin engine bridge via `/usr/lib/libmecabra.dylib`.
//!
//! Dynamically loads Apple's built-in Mecabra engine (the same engine backing macOS SCIM
//! and iOS Chinese keyboards) with zero external crate dependencies, and falls back
//! gracefully to `None` if unavailable or on non-macOS platforms.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MacOsCandidate {
    pub surface: String,
    pub analysis: String,
    /// Apple Mecabra language-model negative log-prob weight (lower = higher frequency).
    /// `None` when the candidate is a multi-word stitched phrase (`i32::MIN` sentinel).
    pub weight: Option<i32>,
    /// Number of dictionary words stitched together (1 = real single lexicon entry).
    pub word_count: usize,
}

#[cfg(target_os = "macos")]
mod imp {
    use std::ffi::{CStr, CString, c_char, c_int, c_void};
    use std::ptr;
    use std::sync::{Mutex, OnceLock};

    use super::MacOsCandidate;

    const RTLD_LAZY: c_int = 0x1;
    const RTLD_LOCAL: c_int = 0x4;
    const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
    const K_MECABRA_SIMPLIFIED_CHINESE_PINYIN: c_int = 2;

    type CFStringRef = *const c_void;
    type MecabraRef = *mut c_void;
    type MecabraCandidateRef = *const c_void;

    unsafe extern "C" {
        fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFStringCreateWithBytes(
            alloc: *const c_void,
            bytes: *const u8,
            num_bytes: isize,
            encoding: u32,
            is_external_representation: bool,
        ) -> CFStringRef;
        fn CFStringGetLength(the_string: CFStringRef) -> isize;
        fn CFStringGetMaximumSizeForEncoding(length: isize, encoding: u32) -> isize;
        fn CFStringGetCString(
            the_string: CFStringRef,
            buffer: *mut c_char,
            buffer_size: isize,
            encoding: u32,
        ) -> bool;
        fn CFRelease(cf: *const c_void);
    }

    type FnCreateWithOptions = unsafe extern "C" fn(c_int, *const c_void) -> MecabraRef;
    type FnAnalyzeString = unsafe extern "C" fn(MecabraRef, CFStringRef, u64) -> c_int;
    type FnGetNextCandidate = unsafe extern "C" fn(MecabraRef) -> MecabraCandidateRef;
    type FnCandidateGetString = unsafe extern "C" fn(MecabraCandidateRef) -> CFStringRef;
    type FnCandidateIsEmoji = unsafe extern "C" fn(MecabraCandidateRef) -> bool;
    type FnCandidateGetWeight = unsafe extern "C" fn(MecabraCandidateRef) -> i32;
    type FnCandidateGetWordCount = unsafe extern "C" fn(MecabraCandidateRef) -> usize;

    struct MecabraEngine {
        instance: MecabraRef,
        analyze_string: FnAnalyzeString,
        get_next_candidate: FnGetNextCandidate,
        candidate_get_surface: FnCandidateGetString,
        candidate_get_analysis: FnCandidateGetString,
        candidate_is_emoji: Option<FnCandidateIsEmoji>,
        candidate_get_weight: Option<FnCandidateGetWeight>,
        candidate_get_word_count: Option<FnCandidateGetWordCount>,
    }

    // SAFETY: Access to `MecabraEngine` is strictly serialized via `Mutex`.
    unsafe impl Send for MecabraEngine {}

    unsafe fn resolve_sym<T>(handle: *mut c_void, name: &str) -> Option<T> {
        let c_name = CString::new(name).ok()?;
        let ptr = unsafe { dlsym(handle, c_name.as_ptr()) };
        if ptr.is_null() {
            None
        } else {
            Some(unsafe { std::mem::transmute_copy(&ptr) })
        }
    }

    fn cfstring_to_rust(cf_str: CFStringRef) -> Option<String> {
        if cf_str.is_null() {
            return None;
        }
        unsafe {
            let len = CFStringGetLength(cf_str);
            if len <= 0 {
                return Some(String::new());
            }
            let max_size = CFStringGetMaximumSizeForEncoding(len, K_CF_STRING_ENCODING_UTF8) + 1;
            if max_size <= 1 || max_size > 65_536 {
                return None;
            }
            let mut buf = vec![0u8; max_size as usize];
            let ok = CFStringGetCString(
                cf_str,
                buf.as_mut_ptr() as *mut c_char,
                max_size,
                K_CF_STRING_ENCODING_UTF8,
            );
            if !ok {
                return None;
            }
            let cstr = CStr::from_ptr(buf.as_ptr() as *const c_char);
            Some(cstr.to_string_lossy().into_owned())
        }
    }

    impl MecabraEngine {
        fn load() -> Option<Self> {
            let lib_path = CString::new("/usr/lib/libmecabra.dylib").ok()?;
            let handle = unsafe { dlopen(lib_path.as_ptr(), RTLD_LAZY | RTLD_LOCAL) };
            if handle.is_null() {
                return None;
            }
            unsafe {
                let create_with_options: FnCreateWithOptions =
                    resolve_sym(handle, "MecabraCreateWithOptions")?;
                let analyze_string: FnAnalyzeString =
                    resolve_sym(handle, "MecabraAnalyzeString")?;
                let get_next_candidate: FnGetNextCandidate =
                    resolve_sym(handle, "MecabraGetNextCandidate")?;
                let candidate_get_surface: FnCandidateGetString =
                    resolve_sym(handle, "MecabraCandidateGetSurface")?;
                let candidate_get_analysis: FnCandidateGetString =
                    resolve_sym(handle, "MecabraCandidateGetAnalysisString")?;
                let candidate_is_emoji: Option<FnCandidateIsEmoji> =
                    resolve_sym(handle, "MecabraCandidateIsEmojiCandidate");
                let candidate_get_weight: Option<FnCandidateGetWeight> =
                    resolve_sym(handle, "MecabraCandidateGetWeight");
                let candidate_get_word_count: Option<FnCandidateGetWordCount> =
                    resolve_sym(handle, "MecabraCandidateGetWordCount");

                let instance =
                    create_with_options(K_MECABRA_SIMPLIFIED_CHINESE_PINYIN, ptr::null());
                if instance.is_null() {
                    return None;
                }
                Some(Self {
                    instance,
                    analyze_string,
                    get_next_candidate,
                    candidate_get_surface,
                    candidate_get_analysis,
                    candidate_is_emoji,
                    candidate_get_weight,
                    candidate_get_word_count,
                })
            }
        }

        fn analyze(&mut self, pinyin: &str, max_candidates: usize) -> Vec<MacOsCandidate> {
            let sanitized: String = pinyin
                .chars()
                .filter(|c| c.is_ascii_alphabetic() || *c == '\'')
                .map(|c| c.to_ascii_lowercase())
                .take(96)
                .collect();
            let trimmed = sanitized.trim_matches('\'');
            if trimmed.is_empty() || max_candidates == 0 {
                return Vec::new();
            }

            let mut out = Vec::with_capacity(max_candidates.min(64));
            unsafe {
                let cf_input = CFStringCreateWithBytes(
                    ptr::null(),
                    trimmed.as_ptr(),
                    trimmed.len() as isize,
                    K_CF_STRING_ENCODING_UTF8,
                    false,
                );
                if cf_input.is_null() {
                    return out;
                }

                let _rc = (self.analyze_string)(self.instance, cf_input, 0);
                // Scan a bit past `max_candidates` because we skip emojis & ASCII echoes.
                let max_scan = (max_candidates * 3).max(60);
                for _ in 0..max_scan {
                    let cand = (self.get_next_candidate)(self.instance);
                    if cand.is_null() {
                        break;
                    }
                    if let Some(is_emoji) = self.candidate_is_emoji
                        && is_emoji(cand)
                    {
                        continue;
                    }
                    let Some(surface) = cfstring_to_rust((self.candidate_get_surface)(cand)) else {
                        continue;
                    };
                    if surface.is_empty() || surface.is_ascii() {
                        continue;
                    }
                    let analysis = cfstring_to_rust((self.candidate_get_analysis)(cand))
                        .unwrap_or_default();
                    let weight = self.candidate_get_weight.and_then(|f| {
                        let w = f(cand);
                        if w > 0 && w != i32::MIN {
                            Some(w)
                        } else {
                            None
                        }
                    });
                    let word_count = self
                        .candidate_get_word_count
                        .map(|f| f(cand).max(1))
                        .unwrap_or(1);
                    if !out.iter().any(|c: &MacOsCandidate| c.surface == surface) {
                        out.push(MacOsCandidate {
                            surface,
                            analysis,
                            weight,
                            word_count,
                        });
                        if out.len() >= max_candidates {
                            break;
                        }
                    }
                }

                CFRelease(cf_input);
            }
            out
        }
    }

    fn engine() -> Option<&'static Mutex<MecabraEngine>> {
        static ENGINE: OnceLock<Option<Mutex<MecabraEngine>>> = OnceLock::new();
        ENGINE.get_or_init(|| MecabraEngine::load().map(Mutex::new)).as_ref()
    }

    pub fn is_available() -> bool {
        engine().is_some()
    }

    pub fn analyze_pinyin(pinyin: &str, max_candidates: usize) -> Option<Vec<MacOsCandidate>> {
        let mutex = engine()?;
        let mut guard = mutex.lock().ok()?;
        Some(guard.analyze(pinyin, max_candidates))
    }

    /// Queries the top non-emoji candidate's LM weight for a single syllable (lower = more frequent).
    pub fn syllable_top_weight(syllable: &str) -> Option<i32> {
        let mutex = engine()?;
        let mut guard = mutex.lock().ok()?;
        guard
            .analyze(syllable, 1)
            .into_iter()
            .next()
            .and_then(|c| c.weight)
    }
}

#[cfg(not(target_os = "macos"))]
mod imp {
    use super::MacOsCandidate;

    pub fn is_available() -> bool {
        false
    }

    pub fn analyze_pinyin(_pinyin: &str, _max_candidates: usize) -> Option<Vec<MacOsCandidate>> {
        None
    }

    pub fn syllable_top_weight(_syllable: &str) -> Option<i32> {
        None
    }
}

pub use imp::{analyze_pinyin, is_available, syllable_top_weight};

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "macos")]
    #[test]
    fn macos_ime_handles_edge_inputs_safely() {
        assert!(is_available());
        assert_eq!(analyze_pinyin("", 10), Some(Vec::new()));
        assert_eq!(analyze_pinyin("'''", 10), Some(Vec::new()));
        assert_eq!(analyze_pinyin("12345!@#", 10), Some(Vec::new()));
        assert_eq!(analyze_pinyin("nihao", 0), Some(Vec::new()));

        // Uppercase & mixed noise should sanitize cleanly
        let upper = analyze_pinyin("NIHAO", 10).unwrap();
        assert_eq!(upper.first().map(|c| c.surface.as_str()), Some("你好"));

        // Over-96-char input should not crash or panic
        let long_input = "ni".repeat(80);
        let long_res = analyze_pinyin(&long_input, 10).unwrap();
        assert!(!long_res.is_empty());

        // No pure ASCII echoes or empty surfaces
        for q in ["nihao", "bangwojianchayixia", "haha", "xin", "huo", "kuai"] {
            let cands = analyze_pinyin(q, 30).unwrap();
            assert!(!cands.is_empty(), "expected candidates for {q}");
            for c in &cands {
                assert!(!c.surface.is_empty());
                assert!(
                    !c.surface.is_ascii(),
                    "unexpected ASCII candidate {:?} for {q}",
                    c.surface
                );
            }
        }
    }
}
