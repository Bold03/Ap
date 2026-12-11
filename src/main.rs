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

use app::{AppState, DragMode};
use gfx::Renderer;
use obj_loader::load_obj;
use egui_winit::State as EguiState;

struct App {
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    state: AppState,
    egui_ctx: egui::Context,
    egui_state: Option<EguiState>,
}

impl App {
    fn new() -> Self {
        Self { 
            window: None, 
            renderer: None, 
            state: AppState::new(),
            egui_ctx: egui::Context::default(),
            egui_state: None,
        }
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
        
        let egui_state = EguiState::new(
            self.egui_ctx.clone(),
            egui::ViewportId::ROOT,
            &window,
            Some(window.scale_factor() as f32),
            None,
            None,
        );
        
        self.window = Some(window);
        self.renderer = Some(renderer);
        self.egui_state = Some(egui_state);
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

        // Berikan event ke egui dulu
        if let Some(egui_state) = &mut self.egui_state {
            let response = egui_state.on_window_event(&window, &event);
            if response.consumed {
                return;
            }
        }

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
                                log::info!("Loaded {} meshes, {} materials", meshes.len(), materials.len());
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

            WindowEvent::MouseInput { state, button, .. } => {
                let pressed = state == ElementState::Pressed;
                match button {
                    MouseButton::Left => {
                        self.state.drag_mode = if pressed { DragMode::Orbit } else { DragMode::None };
                    }
                    MouseButton::Right => {
                        self.state.drag_mode = if pressed { DragMode::Pan } else { DragMode::None };
                    }
                    _ => {}
                }
            }

            WindowEvent::CursorMoved { position, .. } => {
                let dx = position.x - self.state.last_mouse.0;
                let dy = position.y - self.state.last_mouse.1;
                
                match self.state.drag_mode {
                    DragMode::Orbit => self.state.camera.rotate(dx as f32, dy as f32),
                    DragMode::Pan => self.state.camera.pan(dx as f32, dy as f32),
                    DragMode::None => {}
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

            WindowEvent::RedrawRequested => {
                let egui_state = self.egui_state.as_mut().unwrap();
                let raw_input = egui_state.take_egui_input(&window);
                
                let mut changed_texture = None;

                // --- UI PANEL ---
                let full_output = self.egui_ctx.run(raw_input, |ctx| {
                    egui::SidePanel::left("panel").show(ctx, |ui| {
                        ui.heading("Material List");
                        ui.separator();
                        
                        for (i, mat) in renderer.materials.iter().enumerate() {
                            ui.horizontal(|ui| {
                                ui.label(format!("{}. {}", i, mat.name));
                                if ui.button("Ganti Tekstur").clicked() {
                                    changed_texture = Some(i);
                                }
                            });
                        }
                    });
                });

                let shapes = full_output.shapes;
                let textures_delta = full_output.textures_delta;
                
                egui_state.handle_platform_output(&window, full_output.platform_output);

                if let Some(mat_idx) = changed_texture {
                    if let Some(path) = rfd::FileDialog::new()
                        .add_filter("Image", &["png", "jpg", "jpeg", "tga", "bmp"])
                        .pick_file()
                    {
                        renderer.update_single_texture(mat_idx, &path);
                    }
                }

                match renderer.render(&self.state, shapes, textures_delta, &self.egui_ctx) {
                    Ok(_) => {}
                    Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                        renderer.resize(window.inner_size());
                    }
                    Err(wgpu::SurfaceError::OutOfMemory) => event_loop.exit(),
                    Err(wgpu::SurfaceError::Timeout) => {}
                }
            }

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
    std::panic::set_hook(Box::new(|info| {
        eprintln!("🚨 PANIC TERJADI: {}", info);
    }));
    
    env_logger::init();
    let event_loop = EventLoop::new().expect("event loop");
    let mut app = App::new();
    event_loop.run_app(&mut app).expect("run_app");
}