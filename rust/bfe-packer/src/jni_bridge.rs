//! JNI entrypoints for the standalone Android Packer APK (`com.battlefront.eternal.packer.NativePacker`).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use bfe_family::GameFamily;
use jni::objects::{JClass, JObject, JObjectArray, JString, JValue};
use jni::sys::jint;
use jni::JNIEnv;

use crate::hud_upscale::upscale_hud;
use crate::pack_writer::{export_pack, ExportInput};
use crate::pipeline::detect_game_install;

fn throw_runtime(env: &mut JNIEnv, msg: &str) {
    let _ = env.throw_new("java/lang/RuntimeException", msg);
}

fn jstr_to_string(env: &mut JNIEnv, s: &JString) -> Result<String, String> {
    env.get_string(s)
        .map(Into::into)
        .map_err(|e| format!("Invalid JNI string: {e}"))
}

#[no_mangle]
pub extern "system" fn Java_com_battlefront_eternal_packer_NativePacker_nativeInitLogging(
    _env: JNIEnv,
    _class: JClass,
) {
    android_logger::init_once(
        android_logger::Config::default()
            .with_max_level(log::LevelFilter::Info)
            .with_tag("BfePackerNative"),
    );
}

#[no_mangle]
pub extern "system" fn Java_com_battlefront_eternal_packer_NativePacker_nativeRunScriptTool<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    args: JObjectArray<'local>,
) -> JString<'local> {
    let len = match env.get_array_length(&args) {
        Ok(n) => n,
        Err(e) => {
            throw_runtime(&mut env, &format!("Invalid args array: {e}"));
            return JString::default();
        }
    };
    let mut rust_args = Vec::with_capacity(len.max(0) as usize);
    for i in 0..len {
        let obj = match env.get_object_array_element(&args, i) {
            Ok(o) => o,
            Err(e) => {
                throw_runtime(&mut env, &format!("Failed reading arg {i}: {e}"));
                return JString::default();
            }
        };
        let jstr = JString::from(obj);
        match jstr_to_string(&mut env, &jstr) {
            Ok(s) => rust_args.push(s),
            Err(e) => {
                throw_runtime(&mut env, &e);
                return JString::default();
            }
        }
    }
    match bfe_script::tool::run_to_string(&rust_args) {
        Ok(out) => match env.new_string(&out) {
            Ok(js) => js,
            Err(e) => {
                throw_runtime(&mut env, &format!("JNI new_string failed: {e}"));
                JString::default()
            }
        },
        Err(err) => {
            throw_runtime(&mut env, &err);
            JString::default()
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_com_battlefront_eternal_packer_NativePacker_nativeUpscaleHud<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    common_dir: JString<'local>,
    scale: jint,
) -> jint {
    let dir = match jstr_to_string(&mut env, &common_dir) {
        Ok(s) => s,
        Err(e) => {
            throw_runtime(&mut env, &e);
            return 0;
        }
    };
    match upscale_hud(Path::new(&dir), scale.max(2) as u32) {
        Ok(n) => n as jint,
        Err(e) => {
            throw_runtime(&mut env, &e);
            0
        }
    }
}

#[no_mangle]
pub extern "system" fn Java_com_battlefront_eternal_packer_NativePacker_nativeDetectGame<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    dir_path: JString<'local>,
) -> JString<'local> {
    let path_str = match jstr_to_string(&mut env, &dir_path) {
        Ok(s) => s,
        Err(e) => {
            throw_runtime(&mut env, &e);
            return JString::default();
        }
    };
    let json = match detect_game_install(Path::new(&path_str)) {
        Ok(det) => serde_json::to_string(&det).unwrap_or_else(|e| format!("{{\"error\":\"{e}\"}}")),
        Err(err) => serde_json::json!({ "error": err }).to_string(),
    };
    env.new_string(json).unwrap_or_default()
}

#[no_mangle]
pub extern "system" fn Java_com_battlefront_eternal_packer_NativePacker_nativeExportPack<'local>(
    mut env: JNIEnv<'local>,
    _class: JClass<'local>,
    swbf1_dir: JString<'local>,
    swbf2_dir: JString<'local>,
    out_path: JString<'local>,
    tools_dir: JString<'local>,
    listener: JObject<'local>,
) -> JString<'local> {
    let mut inputs: Vec<ExportInput> = Vec::new();
    if !swbf1_dir.is_null() {
        if let Ok(s) = jstr_to_string(&mut env, &swbf1_dir) {
            if !s.trim().is_empty() {
                inputs.push(ExportInput {
                    family: GameFamily::Swbf1,
                    prepared_dir: PathBuf::from(s),
                });
            }
        }
    }
    if !swbf2_dir.is_null() {
        if let Ok(s) = jstr_to_string(&mut env, &swbf2_dir) {
            if !s.trim().is_empty() {
                inputs.push(ExportInput {
                    family: GameFamily::Swbf2,
                    prepared_dir: PathBuf::from(s),
                });
            }
        }
    }
    let out = match jstr_to_string(&mut env, &out_path) {
        Ok(s) => PathBuf::from(s),
        Err(e) => {
            throw_runtime(&mut env, &e);
            return JString::default();
        }
    };
    let tools = if !tools_dir.is_null() {
        jstr_to_string(&mut env, &tools_dir)
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
    } else {
        None
    };

    let mut last_emit: Option<Instant> = None;
    let res = export_pack(&inputs, &out, tools.as_deref(), |phase, file, done, total| {
        // A fast export can otherwise enqueue updates for every chunk of data.
        if listener.is_null()
            || last_emit.is_some_and(|last| last.elapsed() < Duration::from_millis(350))
        {
            return Ok(());
        }
        last_emit = Some(Instant::now());
        env.with_local_frame(2, |env| -> jni::errors::Result<bool> {
            if env.call_method(&listener, "isCancelled", "()Z", &[])?.z()? {
                return Ok(false);
            }
            let phase = env.new_string(phase)?;
            let file = env.new_string(file)?;
            env.call_method(
                &listener,
                "onProgress",
                "(Ljava/lang/String;Ljava/lang/String;JJ)V",
                &[
                    JValue::Object(&phase),
                    JValue::Object(&file),
                    JValue::Long(done as i64),
                    JValue::Long(total as i64),
                ],
            )?;
            Ok(true)
        })
        .map_err(|err| format!("Could not report pack progress: {err}"))
        .and_then(|active| {
            if active { Ok(()) } else { Err("Packaging was interrupted".into()) }
        })
    });

    match res {
        Ok(summary) => {
            let json = serde_json::to_string(&summary).unwrap_or_default();
            env.new_string(json).unwrap_or_default()
        }
        Err(err) => {
            if !env.exception_check().unwrap_or(false) {
                throw_runtime(&mut env, &err);
            }
            JString::default()
        }
    }
}
