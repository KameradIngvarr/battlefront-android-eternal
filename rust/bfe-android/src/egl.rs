//! Dynamic EGL 1.4 + OpenGL ES 3.0 display, context, and window surface lifecycle.

use glow::HasContext;
use khronos_egl as egl;
use std::ffi::{c_void, CStr};
use std::ops::Deref;
use std::ptr;
use std::sync::Arc;

pub type EglInstance = egl::Instance<egl::Dynamic<libloading::Library, egl::EGL1_4>>;

struct SyncEgl(EglInstance);

// `libEGL.so` handle and its symbol lookup entrypoint are thread-safe to share
// across closures while the EGL context stays bound on the render thread.
unsafe impl Send for SyncEgl {}
unsafe impl Sync for SyncEgl {}

impl Deref for SyncEgl {
    type Target = EglInstance;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

pub struct EglState {
    egl: Arc<SyncEgl>,
    display: egl::Display,
    config: egl::Config,
    context: egl::Context,
    surface: Option<egl::Surface>,
    window: *mut ndk_sys::ANativeWindow,
}

impl EglState {
    /// Initializes EGL from `libEGL.so`, creates an OpenGL ES 3.0 context, and attaches
    /// a window surface to `window` (taking ownership of one `ANativeWindow` reference).
    ///
    /// On error, releases `window` cleanly.
    pub unsafe fn create(window: *mut ndk_sys::ANativeWindow) -> Result<Self, String> {
        if window.is_null() {
            return Err("ANativeWindow pointer is null".to_string());
        }

        let init = (|| -> Result<Self, String> {
            let lib = unsafe { libloading::Library::new("libEGL.so") }
                .map_err(|e| format!("Failed loading libEGL.so: {e}"))?;
            let instance = unsafe { egl::DynamicInstance::<egl::EGL1_4>::load_required_from(lib) }
                .map_err(|e| format!("Failed loading EGL 1.4 symbols: {e}"))?;

            let display = unsafe { instance.get_display(egl::DEFAULT_DISPLAY) }
                .ok_or_else(|| "eglGetDisplay(EGL_DEFAULT_DISPLAY) returned null".to_string())?;
            instance
                .initialize(display)
                .map_err(|e| format!("eglInitialize failed: {e}"))?;
            instance
                .bind_api(egl::OPENGL_ES_API)
                .map_err(|e| format!("eglBindAPI(OPENGL_ES_API) failed: {e}"))?;

            let preferred = [
                egl::RENDERABLE_TYPE,
                egl::OPENGL_ES3_BIT,
                egl::SURFACE_TYPE,
                egl::WINDOW_BIT,
                egl::RED_SIZE,
                8,
                egl::GREEN_SIZE,
                8,
                egl::BLUE_SIZE,
                8,
                egl::ALPHA_SIZE,
                8,
                egl::DEPTH_SIZE,
                24,
                egl::STENCIL_SIZE,
                8,
                egl::NONE,
            ];
            let fallback = [
                egl::RENDERABLE_TYPE,
                egl::OPENGL_ES3_BIT,
                egl::SURFACE_TYPE,
                egl::WINDOW_BIT,
                egl::RED_SIZE,
                8,
                egl::GREEN_SIZE,
                8,
                egl::BLUE_SIZE,
                8,
                egl::ALPHA_SIZE,
                8,
                egl::DEPTH_SIZE,
                16,
                egl::NONE,
            ];

            let config = instance
                .choose_first_config(display, &preferred)
                .map_err(|e| format!("eglChooseConfig failed: {e}"))?
                .or_else(|| {
                    instance
                        .choose_first_config(display, &fallback)
                        .ok()
                        .flatten()
                })
                .ok_or_else(|| "No matching OpenGL ES 3.0 EGLConfig found".to_string())?;

            let ctx_attribs = [egl::CONTEXT_CLIENT_VERSION, 3, egl::NONE];
            let context = instance
                .create_context(display, config, None, &ctx_attribs)
                .map_err(|e| format!("eglCreateContext(GLES 3.0) failed: {e}"))?;

            let surface = match unsafe {
                instance.create_window_surface(display, config, window as egl::NativeWindowType, None)
            } {
                Ok(surface) => surface,
                Err(e) => {
                    let _ = instance.destroy_context(display, context);
                    let _ = instance.terminate(display);
                    return Err(format!("eglCreateWindowSurface failed: {e}"));
                }
            };

            if let Err(e) = instance.make_current(display, Some(surface), Some(surface), Some(context)) {
                let _ = instance.destroy_surface(display, surface);
                let _ = instance.destroy_context(display, context);
                let _ = instance.terminate(display);
                return Err(format!("eglMakeCurrent failed: {e}"));
            }

            let _ = instance.swap_interval(display, 1);

            Ok(Self {
                egl: Arc::new(SyncEgl(instance)),
                display,
                config,
                context,
                surface: Some(surface),
                window,
            })
        })();

        if init.is_err() {
            unsafe { ndk_sys::ANativeWindow_release(window) };
        }
        init
    }

    /// Replaces the window surface when Android recreates `ANativeWindow` after backgrounding.
    ///
    /// Takes ownership of one `ANativeWindow` reference from `window` (and releases it on error).
    pub unsafe fn recreate_surface(&mut self, window: *mut ndk_sys::ANativeWindow) -> Result<(), String> {
        if window.is_null() {
            return Err("ANativeWindow pointer is null".to_string());
        }
        unsafe { self.destroy_surface() };

        let surface = match unsafe {
            self.egl
                .create_window_surface(self.display, self.config, window as egl::NativeWindowType, None)
        } {
            Ok(surface) => surface,
            Err(e) => {
                unsafe { ndk_sys::ANativeWindow_release(window) };
                return Err(format!("eglCreateWindowSurface(recreate) failed: {e}"));
            }
        };

        if let Err(e) =
            self.egl
                .make_current(self.display, Some(surface), Some(surface), Some(self.context))
        {
            let _ = self.egl.destroy_surface(self.display, surface);
            unsafe { ndk_sys::ANativeWindow_release(window) };
            return Err(format!("eglMakeCurrent(recreate) failed: {e}"));
        }

        let _ = self.egl.swap_interval(self.display, 1);
        self.surface = Some(surface);
        self.window = window;
        Ok(())
    }

    /// Detaches current context and destroys the EGLSurface without tearing down `EGLContext`.
    pub unsafe fn destroy_surface(&mut self) {
        let _ = self.egl.make_current(self.display, None, None, None);
        if let Some(surface) = self.surface.take() {
            let _ = self.egl.destroy_surface(self.display, surface);
        }
        if !self.window.is_null() {
            unsafe { ndk_sys::ANativeWindow_release(self.window) };
            self.window = ptr::null_mut();
        }
    }

    pub fn get_proc_address(&self, name: &CStr) -> *const c_void {
        let Ok(name_str) = name.to_str() else {
            return ptr::null();
        };
        self.egl
            .get_proc_address(name_str)
            .map_or(ptr::null(), |f| f as *const c_void)
    }

    pub fn proc_loader(&self) -> impl Fn(&CStr) -> *const c_void + Send + Sync + 'static {
        let egl = Arc::clone(&self.egl);
        move |name: &CStr| {
            let Ok(name_str) = name.to_str() else {
                return ptr::null();
            };
            egl.get_proc_address(name_str)
                .map_or(ptr::null(), |f| f as *const c_void)
        }
    }

    pub fn make_glow(&self) -> glow::Context {
        unsafe {
            glow::Context::from_loader_function_cstr(|name| self.get_proc_address(name))
        }
    }

    pub fn has_surface(&self) -> bool {
        self.surface.is_some()
    }

    pub fn swap_buffers(&self) -> Result<(), egl::Error> {
        let Some(surface) = self.surface else {
            return Err(egl::Error::BadSurface);
        };
        self.egl.swap_buffers(self.display, surface)
    }

    pub fn query_size(&self) -> (i32, i32) {
        let Some(surface) = self.surface else {
            return (0, 0);
        };
        let w = self
            .egl
            .query_surface(self.display, surface, egl::WIDTH)
            .unwrap_or(0);
        let h = self
            .egl
            .query_surface(self.display, surface, egl::HEIGHT)
            .unwrap_or(0);
        (w, h)
    }

    pub fn gl_info(&self, gl: &glow::Context) -> (String, String, String) {
        unsafe {
            (
                gl.get_parameter_string(glow::VENDOR),
                gl.get_parameter_string(glow::RENDERER),
                gl.get_parameter_string(glow::VERSION),
            )
        }
    }
}

impl Drop for EglState {
    fn drop(&mut self) {
        unsafe { self.destroy_surface() };
        let _ = self.egl.destroy_context(self.display, self.context);
        let _ = self.egl.terminate(self.display);
    }
}
