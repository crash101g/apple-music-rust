//! Clipboard integration on Android (via `MainActivity` JNI) and stub on tvOS.

use std::borrow::Cow;
use std::path::PathBuf;

const NONE: &str = "there is no clipboard on this device";

pub(crate) struct Clipboard;

pub(crate) struct ImageData {
    pub width: usize,
    pub height: usize,
    pub bytes: Cow<'static, [u8]>,
}

pub(crate) struct Get;

impl Get {
    pub(crate) fn file_list(self) -> Result<Vec<PathBuf>, &'static str> {
        Err(NONE)
    }
}

impl Clipboard {
    pub(crate) fn new() -> Result<Self, &'static str> {
        #[cfg(target_os = "android")]
        {
            Ok(Self)
        }
        #[cfg(not(target_os = "android"))]
        {
            Err(NONE)
        }
    }

    pub(crate) fn get(&mut self) -> Get {
        Get
    }

    pub(crate) fn get_text(&mut self) -> Result<String, &'static str> {
        #[cfg(target_os = "android")]
        {
            let (vm_ptr, act_ptr) = am_platform::android_activity().ok_or(NONE)?;
            let vm = unsafe { jni::JavaVM::from_raw(vm_ptr.cast()) }.map_err(|_| NONE)?;
            let mut env = vm.attach_current_thread().map_err(|_| NONE)?;
            let activity = unsafe { jni::objects::JObject::from_raw(act_ptr.cast()) };
            let value = env
                .call_method(&activity, "getClipboardText", "()Ljava/lang/String;", &[])
                .map_err(|_| {
                    let _ = env.exception_clear();
                    NONE
                })?;
            let obj = value.l().map_err(|_| NONE)?;
            if obj.is_null() {
                return Err(NONE);
            }
            let jstr = jni::objects::JString::from(obj);
            let text: String = env.get_string(&jstr).map_err(|_| NONE)?.into();
            if text.is_empty() {
                Err(NONE)
            } else {
                Ok(text)
            }
        }
        #[cfg(not(target_os = "android"))]
        {
            Err(NONE)
        }
    }

    pub(crate) fn get_image(&mut self) -> Result<ImageData, &'static str> {
        Err(NONE)
    }
}
