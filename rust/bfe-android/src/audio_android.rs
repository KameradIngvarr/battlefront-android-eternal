//! Android audio output backend backed by NDK AAudio (48 kHz stereo `f32`)
//! with automatic fallback to [`HeadlessAudio`] if device stream opening fails.

use bfe_client::{
    app::shell::HeadlessAudio,
    audio::{DynamicOutput, SharedAudioRouter, Status as AudioStatus},
};
use std::sync::{
    atomic::{AtomicBool, AtomicU32, AtomicU64},
    Arc,
};

pub struct AndroidAudio {
    router: Arc<SharedAudioRouter>,
    status: Arc<AudioStatus>,
    backend: AudioBackend,
    paused: bool,
}

enum AudioBackend {
    #[cfg(target_os = "android")]
    AAudio {
        stream: *mut ndk_sys::AAudioStream,
        state: *mut CallbackState,
    },
    #[allow(dead_code)]
    Headless(HeadlessAudio),
}

// `AAudioStream` handle and owned `CallbackState` pointer live exclusively on
// the owner thread (AAudio data callback reads through `user_data` until
// `AAudioStream_close` completes).
unsafe impl Send for AndroidAudio {}

#[cfg(target_os = "android")]
impl Drop for AudioBackend {
    fn drop(&mut self) {
        if let AudioBackend::AAudio { stream, state } = self {
            if !(*stream).is_null() {
                unsafe {
                    let _ = ndk_sys::AAudioStream_requestStop(*stream);
                    let _ = ndk_sys::AAudioStream_close(*stream);
                }
                *stream = std::ptr::null_mut();
            }
            if !(*state).is_null() {
                unsafe {
                    drop(Box::from_raw(*state));
                }
                *state = std::ptr::null_mut();
            }
        }
    }
}

struct CallbackState {
    output: DynamicOutput,
    status: Arc<AudioStatus>,
}

fn new_audio_status() -> Arc<AudioStatus> {
    Arc::new(AudioStatus {
        blocks: AtomicU64::new(0),
        failed: AtomicBool::new(false),
        peak: AtomicU32::new(0),
    })
}

impl AndroidAudio {
    pub fn start(router: Arc<SharedAudioRouter>) -> Self {
        let status = new_audio_status();
        let backend = Self::open_backend(&router, &status);
        Self {
            router,
            status,
            backend,
            paused: false,
        }
    }

    fn open_backend(router: &Arc<SharedAudioRouter>, status: &Arc<AudioStatus>) -> AudioBackend {
        #[cfg(target_os = "android")]
        match Self::start_aaudio(Arc::clone(router), Arc::clone(status)) {
            Ok(backend) => {
                log::info!("AndroidAudio: AAudio 48kHz stereo PCM_FLOAT stream started");
                return backend;
            }
            Err(err) => {
                log::warn!("AndroidAudio: AAudio unavailable ({err}); falling back to HeadlessAudio");
            }
        }
        AudioBackend::Headless(HeadlessAudio::start(
            Arc::clone(router),
            Arc::clone(status),
        ))
    }

    pub fn pause(&mut self) {
        if self.paused {
            return;
        }
        self.paused = true;
        #[cfg(target_os = "android")]
        if let AudioBackend::AAudio { stream, .. } = &self.backend {
            if !stream.is_null() {
                let res = unsafe { ndk_sys::AAudioStream_requestPause(*stream) };
                if res != ndk_sys::AAUDIO_OK as ndk_sys::aaudio_result_t {
                    log::debug!("AndroidAudio: AAudioStream_requestPause returned {res}");
                }
            }
        }
    }

    pub fn resume(&mut self) {
        if !self.paused {
            return;
        }
        self.paused = false;
        #[cfg(target_os = "android")]
        {
            let needs_reopen = match &self.backend {
                AudioBackend::AAudio { stream, .. } if !stream.is_null() => {
                    let res = unsafe { ndk_sys::AAudioStream_requestStart(*stream) };
                    if res != ndk_sys::AAUDIO_OK as ndk_sys::aaudio_result_t {
                        log::warn!("AndroidAudio: AAudioStream_requestStart returned {res}; reopening stream");
                        true
                    } else {
                        false
                    }
                }
                AudioBackend::AAudio { .. } => true,
                AudioBackend::Headless(_) => true,
            };
            if needs_reopen {
                // Assign Headless first so AudioBackend::Drop closes the old AAudioStream before opening a new one.
                self.backend = AudioBackend::Headless(HeadlessAudio::start(
                    Arc::clone(&self.router),
                    Arc::clone(&self.status),
                ));
                self.backend = Self::open_backend(&self.router, &self.status);
            }
        }
    }

    #[cfg(target_os = "android")]
    fn start_aaudio(
        router: Arc<SharedAudioRouter>,
        status: Arc<AudioStatus>,
    ) -> Result<AudioBackend, String> {
        use std::ptr;

        let mut builder: *mut ndk_sys::AAudioStreamBuilder = ptr::null_mut();
        let res = unsafe { ndk_sys::AAudio_createStreamBuilder(&mut builder) };
        if res != ndk_sys::AAUDIO_OK as ndk_sys::aaudio_result_t || builder.is_null() {
            return Err(format!("AAudio_createStreamBuilder failed: {res}"));
        }

        let state_ptr = Box::into_raw(Box::new(CallbackState {
            output: DynamicOutput::new(router, 2),
            status,
        }));

        let mut stream: *mut ndk_sys::AAudioStream = ptr::null_mut();
        let open_res = unsafe {
            ndk_sys::AAudioStreamBuilder_setDirection(
                builder,
                ndk_sys::AAUDIO_DIRECTION_OUTPUT as ndk_sys::aaudio_direction_t,
            );
            ndk_sys::AAudioStreamBuilder_setSampleRate(builder, 48_000);
            ndk_sys::AAudioStreamBuilder_setChannelCount(builder, 2);
            ndk_sys::AAudioStreamBuilder_setFormat(
                builder,
                ndk_sys::AAUDIO_FORMAT_PCM_FLOAT as ndk_sys::aaudio_format_t,
            );
            ndk_sys::AAudioStreamBuilder_setSharingMode(
                builder,
                ndk_sys::AAUDIO_SHARING_MODE_SHARED as ndk_sys::aaudio_sharing_mode_t,
            );
            ndk_sys::AAudioStreamBuilder_setPerformanceMode(
                builder,
                ndk_sys::AAUDIO_PERFORMANCE_MODE_LOW_LATENCY
                    as ndk_sys::aaudio_performance_mode_t,
            );
            ndk_sys::AAudioStreamBuilder_setUsage(
                builder,
                ndk_sys::AAUDIO_USAGE_GAME as ndk_sys::aaudio_usage_t,
            );
            ndk_sys::AAudioStreamBuilder_setDataCallback(
                builder,
                Some(aaudio_data_callback),
                state_ptr.cast(),
            );
            let r = ndk_sys::AAudioStreamBuilder_openStream(builder, &mut stream);
            let _ = ndk_sys::AAudioStreamBuilder_delete(builder);
            r
        };

        if open_res != ndk_sys::AAUDIO_OK as ndk_sys::aaudio_result_t || stream.is_null() {
            unsafe {
                drop(Box::from_raw(state_ptr));
            }
            return Err(format!("AAudioStreamBuilder_openStream failed: {open_res}"));
        }

        let start_res = unsafe { ndk_sys::AAudioStream_requestStart(stream) };
        if start_res != ndk_sys::AAUDIO_OK as ndk_sys::aaudio_result_t {
            unsafe {
                let _ = ndk_sys::AAudioStream_close(stream);
                drop(Box::from_raw(state_ptr));
            }
            return Err(format!("AAudioStream_requestStart failed: {start_res}"));
        }

        Ok(AudioBackend::AAudio {
            stream,
            state: state_ptr,
        })
    }
}

#[cfg(target_os = "android")]
unsafe extern "C" fn aaudio_data_callback(
    _stream: *mut ndk_sys::AAudioStream,
    user_data: *mut std::ffi::c_void,
    audio_data: *mut std::ffi::c_void,
    num_frames: i32,
) -> ndk_sys::aaudio_data_callback_result_t {
    if user_data.is_null() || audio_data.is_null() || num_frames <= 0 {
        return ndk_sys::AAUDIO_CALLBACK_RESULT_CONTINUE as ndk_sys::aaudio_data_callback_result_t;
    }
    let Some(sample_count) = (num_frames as usize).checked_mul(2) else {
        return ndk_sys::AAUDIO_CALLBACK_RESULT_CONTINUE as ndk_sys::aaudio_data_callback_result_t;
    };
    let state = unsafe { &mut *(user_data as *mut CallbackState) };
    let slice = unsafe { std::slice::from_raw_parts_mut(audio_data as *mut f32, sample_count) };
    state.output.fill(slice, &state.status);
    ndk_sys::AAUDIO_CALLBACK_RESULT_CONTINUE as ndk_sys::aaudio_data_callback_result_t
}
