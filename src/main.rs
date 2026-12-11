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

#[derive(serde::Serialize, serde::Deserialize)]
struct MaterialDataJson {
    base: Option<String>,
    normal: Option<String>,
    roughness: Option<String>,
    ao: Option<String>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct ProjectData {
    obj_path: String,
    materials: Vec<MaterialDataJson>,
}

struct App {
    window: Option<Arc<Window>>,
    renderer: Option<Renderer>,
    state: AppState,
    egui_ctx: egui::Context,
    egui_state: Option<EguiState>,
    active_slot: usize,
}

impl App {
    fn new() -> Self {
        Self { 
            window: None, renderer: None, state: AppState::new(),
            egui_ctx: egui::Context::default(), egui_state: None,
            active_slot: 0,
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() { return; }
        let window = Arc::new(
            event_loop.create_window(
                Window::default_attributes().with_title("OBJ Per-Face Texturer").with_inner_size(LogicalSize::new(1280.0, 720.0))
            ).expect("create window"),
        );
        self.state.camera.aspect = window.inner_size().width as f32 / window.inner_size().height.max(1) as f32;

        let renderer = pollster::block_on(Renderer::new(window.clone()));
        let egui_state = EguiState::new(
            self.egui_ctx.clone(), egui::ViewportId::ROOT, &window, Some(window.scale_factor() as f32), None, None,
        );
        
        self.window = Some(window);
        self.renderer = Some(renderer);
        self.egui_state = Some(egui_state);
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        let Some(window) = self.window.clone() else { return };
        let Some(renderer) = self.renderer.as_mut() else { return };

        if let WindowEvent::DroppedFile(ref path) = event {
            let ext = path.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
            if ext == "obj" {
                match load_obj(path.to_str().unwrap_or("")) {
                    Ok((meshes, materials)) => {
                        renderer.load_model(&meshes, &materials);
                        self.state.model_path = Some(path.clone());
                        self.state.selected_material = None;
                    }
                    Err(e) => log::error!("Failed to load OBJ: {e}"),
                }
            } else if ["png", "jpg", "jpeg", "tga", "bmp", "hdr"].contains(&ext.as_str()) {
                if let Some(mat_idx) = self.state.selected_material {
                    // Kalau ada material yang dipilih, masukin ke Slot
                    renderer.update_texture_slot(mat_idx, self.active_slot, path);
                } else {
                    // Kalau nggak ada material yang dipilih, jadikan Environment Map
                    renderer.load_environment(path);
                }
            }
            return;
        }

        if let Some(egui_state) = &mut self.egui_state {
            let response = egui_state.on_window_event(&window, &event);
            if response.consumed { return; }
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
                event: KeyEvent { physical_key: PhysicalKey::Code(code), state: ElementState::Pressed, .. }, ..
            } => match code {
                KeyCode::Escape => event_loop.exit(),
                KeyCode::KeyI => {
                    if let Some(path) = rfd::FileDialog::new().add_filter("OBJ", &["obj"]).pick_file() {
                        if let Ok((meshes, materials)) = load_obj(path.to_str().unwrap_or("")) {
                            renderer.load_model(&meshes, &materials);
                            self.state.model_path = Some(path);
                            self.state.selected_material = None;
                        }
                    }
                }
                _ => {}
            },
            WindowEvent::MouseInput { state, button, .. } => {
                let pressed = state == ElementState::Pressed;
                match button {
                    MouseButton::Left => self.state.drag_mode = if pressed { DragMode::Orbit } else { DragMode::None },
                    MouseButton::Right => self.state.drag_mode = if pressed { DragMode::Pan } else { DragMode::None },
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
                let mut current_selection = self.state.selected_material;
                let mut current_slot = self.active_slot;
                let mut save_requested = false;
                let mut load_requested = false;
                let mut load_env_requested = false;

                let full_output = self.egui_ctx.run(raw_input, |ctx| {
                    egui::SidePanel::left("panel").show(ctx, |ui| {
                        ui.heading("Project");
                        ui.horizontal(|ui| {
                            if ui.button("💾 Save").clicked() { save_requested = true; }
                            if ui.button("📂 Load").clicked() { load_requested = true; }
                        });
                        
                        if ui.button("🌄 Load Environment Map").clicked() { load_env_requested = true; }
                        ui.label("(Atau Drag & Drop gambar tanpa memilih material)");
                        ui.separator();
                        
                        ui.heading("Material List");
                        for (i, mat) in renderer.materials.iter().enumerate() {
                            ui.horizontal(|ui| {
                                if ui.selectable_label(current_selection == Some(i), format!("{}. {}", i, mat.name)).clicked() {
                                    current_selection = Some(i);
                                }
                            });
                        }

                        ui.separator();
                        ui.heading("Texture Slot");
                        ui.label("Pilih slot, lalu Drag & Drop gambar:");
                        ui.horizontal(|ui| {
                            if ui.selectable_label(current_slot == 0, "Base").clicked() { current_slot = 0; }
                            if ui.selectable_label(current_slot == 1, "Normal").clicked() { current_slot = 1; }
                            if ui.selectable_label(current_slot == 2, "Rough").clicked() { current_slot = 2; }
                            if ui.selectable_label(current_slot == 3, "AO").clicked() { current_slot = 3; }
                        });
                        
                        if ui.button("Pilih File Manual").clicked() {
                            if current_selection.is_some() { changed_texture = Some(current_selection.unwrap()); }
                        }
                    });
                });

                self.state.selected_material = current_selection;
                self.active_slot = current_slot;
                
                let shapes = full_output.shapes;
                let textures_delta = full_output.textures_delta;
                egui_state.handle_platform_output(&window, full_output.platform_output);

                if let Some(mat_idx) = changed_texture {
                    if let Some(path) = rfd::FileDialog::new().add_filter("Image", &["png", "jpg", "jpeg"]).pick_file() {
                        renderer.update_texture_slot(mat_idx, self.active_slot, &path);
                    }
                }

                if load_env_requested {
                    if let Some(path) = rfd::FileDialog::new().add_filter("Image", &["png", "jpg", "jpeg", "hdr"]).pick_file() {
                        renderer.load_environment(&path);
                    }
                }

                if save_requested {
                    if let Some(obj_path) = &self.state.model_path {
                        if let Some(json_path) = rfd::FileDialog::new().add_filter("Project", &["json"]).save_file() {
                            let paths = renderer.get_texture_paths();
                            let materials_json: Vec<MaterialDataJson> = paths.iter().map(|(b, n, r, a)| {
                                MaterialDataJson {
                                    base: b.as_ref().map(|p| p.to_string_lossy().to_string()),
                                    normal: n.as_ref().map(|p| p.to_string_lossy().to_string()),
                                    roughness: r.as_ref().map(|p| p.to_string_lossy().to_string()),
                                    ao: a.as_ref().map(|p| p.to_string_lossy().to_string()),
                                }
                            }).collect();

                            let data = ProjectData { obj_path: obj_path.to_string_lossy().to_string(), materials: materials_json };
                            if let Ok(json) = serde_json::to_string_pretty(&data) { let _ = std::fs::write(&json_path, json); }
                        }
                    }
                }

                if load_requested {
                    if let Some(json_path) = rfd::FileDialog::new().add_filter("Project", &["json"]).pick_file() {
                        if let Ok(content) = std::fs::read_to_string(&json_path) {
                            if let Ok(data) = serde_json::from_str::<ProjectData>(&content) {
                                if let Ok((meshes, materials)) = load_obj(&data.obj_path) {
                                    renderer.load_model(&meshes, &materials);
                                    self.state.model_path = Some(std::path::PathBuf::from(&data.obj_path));
                                    
                                    let paths: Vec<(Option<std::path::PathBuf>, Option<std::path::PathBuf>, Option<std::path::PathBuf>, Option<std::path::PathBuf>)> = data.materials.iter().map(|m| {
                                        (
                                            m.base.as_ref().map(std::path::PathBuf::from),
                                            m.normal.as_ref().map(std::path::PathBuf::from),
                                            m.roughness.as_ref().map(std::path::PathBuf::from),
                                            m.ao.as_ref().map(std::path::PathBuf::from)
                                        )
                                    }).collect();
                                    
                                    renderer.apply_texture_paths(&paths);
                                }
                            }
                        }
                    }
                }

                match renderer.render(&self.state, shapes, textures_delta, &self.egui_ctx) {
                    Ok(_) => {}
                    Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => renderer.resize(window.inner_size()),
                    Err(wgpu::SurfaceError::OutOfMemory) => event_loop.exit(),
                    Err(wgpu::SurfaceError::Timeout) => {}
                }
            }
            _ => {}
        }
    }

    fn about_to_wait(&mut self, _event_loop: &ActiveEventLoop) {
        if let Some(w) = &self.window { w.request_redraw(); }
    }
}

fn main() {
    std::panic::set_hook(Box::new(|info| { eprintln!("🚨 PANIC TERJADI: {}", info); }));
    env_logger::init();
    let event_loop = EventLoop::new().expect("event loop");
    let mut app = App::new();
    event_loop.run_app(&mut app).expect("run_app");
}