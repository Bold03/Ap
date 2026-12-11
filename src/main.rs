mod app;
mod gfx;
mod obj_loader;

use std::sync::Arc;
use winit::{
    application::ApplicationHandler,
    dpi::LogicalSize,
    event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta, WindowEvent},
    event_loop::{ActiveEventLoop, EventLoop},
    keyboard::{KeyCode, PhysicalKey},
    window::{Window, WindowId},
};

use app::AppState;
use gfx::Renderer;
use obj_loader::load_obj;

struct App {
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    state: AppState,
}

impl App {
    fn new() -> Self {
        Self { window: None, renderer: None, state: AppState::new() }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let window = Arc::new(
            event_loop
                .create_window(
                    Window::default_attributes()
                        .with_title("OBJ Per-Face Texturer")
                        .with_inner_size(LogicalSize::new(1280.0, 720.0)),
                )
                .expect("create window"),
        );
        self.state.camera.aspect =
            window.inner_size().width as f32 / window.inner_size().height.max(1) as f32;

        let renderer = pollster::block_on(Renderer::new(window.clone()));
        self.window = Some(window);
        self.renderer = Some(renderer);
        log::info!("Window ready. Press I = import OBJ, T = pick texture.");
    }

    fn window_event(
        &mut self,
        event_loop: &ActiveEventLoop,
        _id: WindowId,
        event: WindowEvent,
    ) {
        let Some(window) = self.window.clone() else { return };
        let Some(renderer) = self.renderer.as_mut() else { return };

        match event {
            WindowEvent::CloseRequested => event_loop.exit(),

            WindowEvent::Resized(size) => {
                if size.width > 0 && size.height > 0 {
                    renderer.resize(size);
                    self.state.camera.aspect = size.width as f32 / size.height as f32;
                }
            }

            WindowEvent::KeyboardInput {
                event:
                    KeyEvent {
                        physical_key: PhysicalKey::Code(code),
                        state: ElementState::Pressed,
                        ..
                    },
                ..
            } => match code {
                KeyCode::Escape => event_loop.exit(),
                KeyCode::KeyI => {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("OBJ", &["obj"])
                        .pick_file()
                    {
                        match load_obj(path.to_str().unwrap_or("")) {
                            Ok((meshes, materials)) => {
                                renderer.load_model(&meshes, &materials);
                                self.state.model_path = Some(path);
                                log::info!(
                                    "Loaded {} meshes, {} materials",
                                    meshes.len(),
                                    materials.len()
                                );
                            }
                            Err(e) => log::error!("Failed to load OBJ: {e}"),
                        }
                    }
                }
                KeyCode::KeyT => {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("Image", &["png", "jpg", "jpeg", "tga", "bmp"])
                        .pick_file()
                    {
                        renderer.replace_all_textures(&path);
                        log::info!("Replaced textures with {:?}", path);
                    }
                }
                _ => {}
            },

            WindowEvent::MouseInput {
                state,
                button: MouseButton::Left,
                ..
            } => {
                self.state.mouse_down = state == ElementState::Pressed;
            }

            WindowEvent::CursorMoved { position, .. } => {
                if self.state.mouse_down {
                    let dx = position.x - self.state.last_mouse.0;
                    let dy = position.y - self.state.last_mouse.1;
                    self.state.camera.rotate(dx as f32, dy as f32);
                }
                self.state.last_mouse = (position.x, position.y);
            }

            WindowEvent::MouseWheel { delta, .. } => {
                let d = match delta {
                    MouseScrollDelta::LineDelta(_, y) => y,
                    MouseScrollDelta::PixelDelta(p) => p.y as f32 * 0.01,
                };
                self.state.camera.zoom(d);
            }

            WindowEvent::RedrawRequested => match renderer.render(&self.state) {
                Ok(_) => {}
                Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                    renderer.resize(window.inner_size());
                }
                Err(wgpu::SurfaceError::OutOfMemory) => event_loop.exit(),
                Err(wgpu::SurfaceError::Timeout) => {}
            },

            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(w) = &self.window {
            w.request_redraw();
        }
    }
}

fn main() {
    env_logger::init();
    let event_loop = EventLoop::new().expect("event loop");
    let mut app = App::new();
    event_loop.run_app(&mut app).expect("run_app");
}