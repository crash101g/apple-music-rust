//! Clipboard integration on Android (via `MainActivity` JNI) and stub on tvOS.

pub(crate) struct Clipboard;

impl Clipboard {
    pub(crate) fn new() -> Result<Self, ()> {
        #[cfg(target_os = "android")]
        {
            Ok(Self)
        }
        #[cfg(not(target_os = "android"))]
        {
            Err(())
        }
    }

    pub(crate) fn get_text(&mut self) -> Result<String, ()> {
        #[cfg(target_os = "android")]
        {
            android::get_text()
        }
        #[cfg(not(target_os = "android"))]
        {
            Err(())
        }
    }

    pub(crate) fn set_text(&mut self, text: impl Into<String>) -> Result<(), ()> {
        #[cfg(target_os = "android")]
        {
            android::set_text(&text.into())
        }
        #[cfg(not(target_os = "android"))]
        {
            let _ = text;
            Err(())
        }
    }
}

#[cfg(target_os = "android")]
mod android {
    use jni::objects::{JObject, JString, JValue};
    use jni::JavaVM;

    pub fn get_text() -> Result<String, ()> {
        let (vm_ptr, act_ptr) = crate::app::android_activity().ok_or(())?;
        let vm = unsafe { JavaVM::from_raw(vm_ptr.cast()) }.map_err(|_| ())?;
        let mut env = vm.attach_current_thread().map_err(|_| ())?;
        let activity = unsafe { JObject::from_raw(act_ptr.cast()) };
        let value = env
            .call_method(&activity, "getClipboardText", "()Ljava/lang/String;", &[])
            .map_err(|_| {
                let _ = env.exception_clear();
            })?;
        let obj = value.l().map_err(|_| ())?;
        if obj.is_null() {
            return Ok(String::new());
        }
        let jstr = JString::from(obj);
        let text: String = env.get_string(&jstr).map_err(|_| ())?.into();
        if text.is_empty() {
            Err(())
        } else {
            Ok(text)
        }
    }

    pub fn set_text(text: &str) -> Result<(), ()> {
        let (vm_ptr, act_ptr) = crate::app::android_activity().ok_or(())?;
        let vm = unsafe { JavaVM::from_raw(vm_ptr.cast()) }.map_err(|_| ())?;
        let mut env = vm.attach_current_thread().map_err(|_| ())?;
        let activity = unsafe { JObject::from_raw(act_ptr.cast()) };
        let jstr = env.new_string(text).map_err(|_| ())?;
        env.call_method(
            &activity,
            "setClipboardText",
            "(Ljava/lang/String;)V",
            &[JValue::Object(&jstr)],
        )
        .map_err(|_| {
            let _ = env.exception_clear();
        })?;
        Ok(())
    }
}
