mod app;
mod gfx;
mod obj_loader;

use std::sync::Arc;
use std::path::PathBuf;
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
    thumbnails: std::collections::HashMap<PathBuf, egui::TextureHandle>,
}

impl App {
    fn new() -> Self {
        Self { 
            window: None, renderer: None, state: AppState::new(),
            egui_ctx: egui::Context::default(), egui_state: None,
            active_slot: 0, thumbnails: std::collections::HashMap::new(),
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
                        self.state.current_model = Some((meshes, materials)); // Simpan di RAM
                    }
                    Err(e) => log::error!("Failed to load OBJ: {e}"),
                }
            } else if ["png", "jpg", "jpeg", "tga", "bmp", "hdr"].contains(&ext.as_str()) {
                if let Some(mat_idx) = self.state.selected_material {
                    renderer.update_texture_slot(mat_idx, self.active_slot, path);
                } else {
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
                            self.state.current_model = Some((meshes, materials)); // Simpan di RAM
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
                let mut clear_requested = None;
                let mut export_requested = false; // <--- BARU

                let thumbnails = &mut self.thumbnails;
                let egui_ctx = &self.egui_ctx;

                let full_output = self.egui_ctx.run(raw_input, |ctx| {
                    egui::SidePanel::left("panel").show(ctx, |ui| {
                        ui.heading("Project");
                        ui.horizontal(|ui| {
                            if ui.button("💾 Save").clicked() { save_requested = true; }
                            if ui.button("📂 Load").clicked() { load_requested = true; }
                            if ui.button("📤 Export OBJ").clicked() { export_requested = true; } // TOMBOL EXPORT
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

                        if let Some(mat_idx) = current_selection {
                            if let Some(mat) = renderer.materials.get(mat_idx) {
                                ui.separator();
                                ui.label("Preview Slot:");
                                let mut render_slot_row = |ui: &mut egui::Ui, slot_idx: usize, name: &str, path_opt: &Option<PathBuf>| {
                                    ui.horizontal(|ui| {
                                        ui.label(format!("{}:", name));
                                        if let Some(path) = path_opt {
                                            let texture_handle = thumbnails.entry(path.clone()).or_insert_with(|| {
                                                if let Ok(img) = image::open(path) {
                                                    let img = img.thumbnail(32, 32).to_rgba8();
                                                    let color_image = egui::ColorImage::from_rgba_unmultiplied([img.width() as usize, img.height() as usize], img.as_raw());
                                                    egui_ctx.load_texture(path.to_string_lossy(), color_image, Default::default())
                                                } else {
                                                    egui_ctx.load_texture("fallback", egui::ColorImage::new([1, 1], egui::Color32::RED), Default::default())
                                                }
                                            });
                                            ui.image((texture_handle.id(), egui::vec2(32.0, 32.0)));
                                            if ui.button("❌").clicked() { clear_requested = Some((mat_idx, slot_idx)); }
                                        } else {
                                            ui.label("(Kosong)");
                                        }
                                    });
                                };

                                render_slot_row(ui, 0, "Base", &mat.base_color_path);
                                render_slot_row(ui, 1, "Normal", &mat.normal_path);
                                render_slot_row(ui, 2, "Rough", &mat.roughness_path);
                                render_slot_row(ui, 3, "AO", &mat.ao_path);
                            }
                        }

                        ui.separator();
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

                // --- LOGIKA EXPORT OBJ ---
                if export_requested {
                    if let Some((meshes, materials)) = &self.state.current_model {
                        if let Some(folder) = rfd::FileDialog::new().pick_folder() {
                            let mut mtl_content = String::new();
                            let mut obj_content = String::new();
                            obj_content.push_str("mtllib model.mtl\n");

                            // 1. GENERATE MTL & COPY TEXTURES
                            for (i, mat) in materials.iter().enumerate() {
                                let mat_name = format!("Material_{}", i);
                                mtl_content.push_str(&format!("newmtl {}\n", mat_name));
                                mtl_content.push_str("Ka 1.0 1.0 1.0\nKd 1.0 1.0 1.0\nKs 0.0 0.0 0.0\nNs 10.0\nd 1.0\nillum 2\n");

                                let copy_tex = |path_opt: &Option<PathBuf>, prefix: &str, mtl_key: &str, mtl: &mut String| {
                                    if let Some(path) = path_opt {
                                        if let Some(ext) = path.extension() {
                                            let new_filename = format!("mat{}_{}.{}", i, prefix, ext.to_string_lossy());
                                            let dest_path = folder.join(&new_filename);
                                            if std::fs::copy(path, &dest_path).is_ok() {
                                                mtl.push_str(&format!("{} {}\n", mtl_key, new_filename));
                                            }
                                        }
                                    }
                                };

                                copy_tex(&mat.diffuse_path, "base", "map_Kd", &mut mtl_content);
                                copy_tex(&mat.normal_path, "normal", "map_Bump", &mut mtl_content); // map_Bump sering dipakai di Blender
                                copy_tex(&mat.ao_path, "ao", "map_Ka", &mut mtl_content);
                                // Roughness biasanya tidak standar di MTL klasik, kita skip atau kasih comment
                                mtl_content.push_str("\n");
                            }

                            // 2. GENERATE OBJ (Vertices & Faces)
                            let mut v_offset = 1;
                            for mesh in meshes {
                                for v in &mesh.vertices {
                                    obj_content.push_str(&format!("v {} {} {}\n", v.position[0], v.position[1], v.position[2]));
                                }
                                for v in &mesh.vertices {
                                    obj_content.push_str(&format!("vt {} {}\n", v.uv[0], v.uv[1]));
                                }
                                for v in &mesh.vertices {
                                    obj_content.push_str(&format!("vn {} {} {}\n", v.normal[0], v.normal[1], v.normal[2]));
                                }

                                let mat_name = format!("Material_{}", mesh.material_index);
                                obj_content.push_str(&format!("usemtl {}\n", mat_name));

                                for chunk in mesh.indices.chunks(3) {
                                    if chunk.len() == 3 {
                                        let i1 = chunk[0] as usize + v_offset;
                                        let i2 = chunk[1] as usize + v_offset;
                                        let i3 = chunk[2] as usize + v_offset;
                                        // Single index format (v/vt/vn sama)
                                        obj_content.push_str(&format!("f {0}/{0}/{0} {1}/{1}/{1} {2}/{2}/{2}\n", i1, i2, i3));
                                    }
                                }
                                v_offset += mesh.vertices.len();
                            }

                            // 3. TULIS FILE
                            let _ = std::fs::write(folder.join("model.mtl"), mtl_content);
                            let _ = std::fs::write(folder.join("model.obj"), obj_content);
                            log::info!("Berhasil export ke {:?}", folder);
                        }
                    } else {
                        log::warn!("Belum ada model yang di-load buat di-export!");
                    }
                }

                if let Some((mat_idx, slot_idx)) = clear_requested {
                    renderer.clear_texture_slot(mat_idx, slot_idx);
                }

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
                                    self.state.current_model = Some((meshes, materials)); // Simpan di RAM
                                    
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