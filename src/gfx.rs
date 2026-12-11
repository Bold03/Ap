use std::path::{Path, PathBuf};
use std::sync::Arc;
use cgmath::SquareMatrix;
use wgpu::util::DeviceExt;
use winit::{dpi::PhysicalSize, window::Window};
use egui_wgpu::ScreenDescriptor;

use crate::app::AppState;
use crate::obj_loader::{MaterialData, MeshData, Vertex};

#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct CameraUniform {
    view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 3],
    _padding: f32,
}

#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct GridVertex {
    pos: [f32; 3],
    color: [f32; 4],
}

pub struct GpuMaterial {
    pub name: String,
    pub bind_group: wgpu::BindGroup,
    pub base_color_path: Option<PathBuf>,
    pub normal_path: Option<PathBuf>,
    pub roughness_path: Option<PathBuf>,
    pub ao_path: Option<PathBuf>,
}

struct GpuMesh {
    vertex_buffer: wgpu::Buffer,
    index_buffer: wgpu::Buffer,
    num_indices: u32,
    material_index: usize,
}

pub struct Renderer {
    surface: wgpu::Surface<'static>,
    device: wgpu::Device,
    queue: wgpu::Queue,
    config: wgpu::SurfaceConfiguration,
    egui_renderer: egui_wgpu::Renderer,

    pipeline: wgpu::RenderPipeline,
    grid_pipeline: wgpu::RenderPipeline,
    grid_vertex_buffer: wgpu::Buffer,
    grid_vertex_count: u32,

    camera_buffer: wgpu::Buffer,
    camera_bgl: wgpu::BindGroupLayout,
    camera_bind_group: wgpu::BindGroup,
    material_bgl: wgpu::BindGroupLayout,

    pub meshes: Vec<GpuMesh>,
    pub materials: Vec<GpuMaterial>,

    depth_view: wgpu::TextureView,
    #[allow(dead_code)]
    depth_texture: wgpu::Texture,
}

impl Renderer {
    pub async fn new(window: Arc<Window>) -> Self {
        let size = window.inner_size();
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::default());
        let surface = instance.create_surface(window.clone()).expect("create surface");
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: Some(&surface),
                force_fallback_adapter: false,
            })
            .await
            .expect("no adapter");

        let (device, queue) = adapter
            .request_device(
                &wgpu::DeviceDescriptor {
                    label: Some("device"),
                    required_features: wgpu::Features::empty(),
                    required_limits: wgpu::Limits::default(),
                    memory_hints: wgpu::MemoryHints::default(),
                },
                None,
            )
            .await
            .expect("request device");

        let caps = surface.get_capabilities(&adapter);
        let format = caps.formats.iter().find(|f| f.is_srgb()).copied().unwrap_or(caps.formats[0]);

        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: size.width.max(1),
            height: size.height.max(1),
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&device, &config);

        let egui_renderer = egui_wgpu::Renderer::new(&device, format, None, 1, false);

        let camera_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("camera"),
            contents: bytemuck::cast_slice(&[CameraUniform {
                view_proj: cgmath::Matrix4::<f32>::identity().into(),
                camera_pos: [0.0, 0.0, 0.0],
                _padding: 0.0,
            }]),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let camera_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("camera_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX | wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let (def_env_view, def_env_sampler) = default_env_texture(&device, &queue);
        let camera_bind_group = create_camera_bg(&device, &camera_bgl, &camera_buffer, &def_env_view, &def_env_sampler);

        let material_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("material_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry { binding: 0, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 2, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 3, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false }, count: None },
                wgpu::BindGroupLayoutEntry { binding: 4, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("shader"), source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("pipeline_layout"), bind_group_layouts: &[&camera_bgl, &material_bgl], push_constant_ranges: &[],
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("pipeline"), layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader, entry_point: "vs_main",
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[
                        wgpu::VertexAttribute { offset: 0, shader_location: 0, format: wgpu::VertexFormat::Float32x3 },
                        wgpu::VertexAttribute { offset: 12, shader_location: 1, format: wgpu::VertexFormat::Float32x3 },
                        wgpu::VertexAttribute { offset: 24, shader_location: 2, format: wgpu::VertexFormat::Float32x2 },
                    ],
                }],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader, entry_point: "fs_main",
                targets: &[Some(wgpu::ColorTargetState { format, blend: Some(wgpu::BlendState::REPLACE), write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleList, cull_mode: None, ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float, depth_write_enabled: true, depth_compare: wgpu::CompareFunction::Less,
                stencil: wgpu::StencilState::default(), bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(), multiview: None, cache: None,
        });

        let grid_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("grid_pipeline_layout"), bind_group_layouts: &[&camera_bgl], push_constant_ranges: &[],
        });

        let grid_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("grid_pipeline"), layout: Some(&grid_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader, entry_point: "vs_grid",
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<GridVertex>() as u64, step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &[
                        wgpu::VertexAttribute { offset: 0, shader_location: 0, format: wgpu::VertexFormat::Float32x3 },
                        wgpu::VertexAttribute { offset: 12, shader_location: 1, format: wgpu::VertexFormat::Float32x4 },
                    ],
                }],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader, entry_point: "fs_grid",
                targets: &[Some(wgpu::ColorTargetState { format, blend: Some(wgpu::BlendState::ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::LineList, ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float, depth_write_enabled: true, depth_compare: wgpu::CompareFunction::Less,
                stencil: wgpu::StencilState::default(), bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(), multiview: None, cache: None,
        });

        let mut grid_vertices = Vec::new();
        let limit = 50;
        for i in -limit..=limit {
            let f = i as f32;
            let color_x = if i == 0 { [0.8, 0.2, 0.2, 1.0] } else { [0.3, 0.3, 0.3, 0.6] };
            grid_vertices.push(GridVertex { pos: [-50.0, 0.0, f], color: color_x });
            grid_vertices.push(GridVertex { pos: [50.0, 0.0, f], color: color_x });
            let color_z = if i == 0 { [0.2, 0.2, 0.8, 1.0] } else { [0.3, 0.3, 0.3, 0.6] };
            grid_vertices.push(GridVertex { pos: [f, 0.0, -50.0], color: color_z });
            grid_vertices.push(GridVertex { pos: [f, 0.0, 50.0], color: color_z });
        }

        let grid_vertex_count = grid_vertices.len() as u32;
        let grid_vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("grid_vb"), contents: bytemuck::cast_slice(&grid_vertices), usage: wgpu::BufferUsages::VERTEX,
        });

        let (depth_texture, depth_view) = create_depth(&device, config.width, config.height);

        Self {
            surface, device, queue, config, egui_renderer, pipeline, 
            grid_pipeline, grid_vertex_buffer, grid_vertex_count,
            camera_buffer, camera_bgl, camera_bind_group, material_bgl,
            meshes: Vec::new(), materials: Vec::new(),
            depth_texture, depth_view,
        }
    }

    pub fn resize(&mut self, size: PhysicalSize<u32>) {
        if size.width == 0 || size.height == 0 { return; }
        self.config.width = size.width;
        self.config.height = size.height;
        self.surface.configure(&self.device, &self.config);
        let (t, v) = create_depth(&self.device, self.config.width, self.config.height);
        self.depth_texture = t;
        self.depth_view = v;
    }

    pub fn load_environment(&mut self, path: &Path) {
        if let Ok((view, sampler)) = load_texture(&self.device, &self.queue, path, false) {
            self.camera_bind_group = create_camera_bg(&self.device, &self.camera_bgl, &self.camera_buffer, &view, &sampler);
            log::info!("Environment map updated with {:?}", path);
        } else {
            log::error!("Failed to load environment map");
        }
    }

    pub fn load_model(&mut self, meshes: &[MeshData], materials: &[MaterialData]) {
        self.meshes.clear();
        self.materials.clear();

        for mat in materials {
            let (base_view, _) = match &mat.diffuse_path {
                Some(p) if p.exists() => load_texture(&self.device, &self.queue, p, false).unwrap_or_else(|_| white_texture(&self.device, &self.queue)),
                _ => white_texture(&self.device, &self.queue),
            };
            let (normal_view, _) = match &mat.normal_path {
                Some(p) if p.exists() => load_texture(&self.device, &self.queue, p, true).unwrap_or_else(|_| flat_normal_texture(&self.device, &self.queue)),
                _ => flat_normal_texture(&self.device, &self.queue),
            };
            let (rough_view, sampler) = default_roughness_texture(&self.device, &self.queue);
            let (ao_view, _) = match &mat.ao_path {
                Some(p) if p.exists() => load_texture(&self.device, &self.queue, p, false).unwrap_or_else(|_| default_ao_texture(&self.device, &self.queue)),
                _ => default_ao_texture(&self.device, &self.queue),
            };

            let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("material_bg"), layout: &self.material_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&base_view) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&normal_view) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&rough_view) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&ao_view) },
                    wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(&sampler) },
                ],
            });

            self.materials.push(GpuMaterial {
                name: mat.name.clone(), bind_group,
                base_color_path: mat.diffuse_path.clone(), normal_path: mat.normal_path.clone(), roughness_path: None, ao_path: mat.ao_path.clone(),
            });
        }

        for mesh in meshes {
            let vertex_buffer = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("vb"), contents: bytemuck::cast_slice(&mesh.vertices), usage: wgpu::BufferUsages::VERTEX,
            });
            let index_buffer = self.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("ib"), contents: bytemuck::cast_slice(&mesh.indices), usage: wgpu::BufferUsages::INDEX,
            });
            self.meshes.push(GpuMesh {
                vertex_buffer, index_buffer, num_indices: mesh.indices.len() as u32,
                material_index: mesh.material_index.min(self.materials.len() - 1),
            });
        }
    }

    pub fn update_texture_slot(&mut self, material_index: usize, slot: usize, path: &Path) {
        let is_normal = slot == 1;
        if let Ok((new_view, new_sampler)) = load_texture(&self.device, &self.queue, path, is_normal) {
            if let Some(mat) = self.materials.get_mut(material_index) {
                let (base_view, normal_view, rough_view, ao_view) = match slot {
                    0 => {
                        let (n, _) = match &mat.normal_path { Some(p) if p.exists() => load_texture(&self.device, &self.queue, p, true).unwrap_or_else(|_| flat_normal_texture(&self.device, &self.queue)), _ => flat_normal_texture(&self.device, &self.queue) };
                        let (r, _) = match &mat.roughness_path { Some(p) if p.exists() => load_texture(&self.device, &self.queue, p, false).unwrap_or_else(|_| default_roughness_texture(&self.device, &self.queue)), _ => default_roughness_texture(&self.device, &self.queue) };
                        let (a, _) = match &mat.ao_path { Some(p) if p.exists() => load_texture(&self.device, &self.queue, p, false).unwrap_or_else(|_| default_ao_texture(&self.device, &self.queue)), _ => default_ao_texture(&self.device, &self.queue) };
                        (new_view, n, r, a)
                    }
                    1 => {
                        let (b, _) = match &mat.base_color_path { Some(p) if p.exists() => load_texture(&self.device, &self.queue, p, false).unwrap_or_else(|_| white_texture(&self.device, &self.queue)), _ => white_texture(&self.device, &self.queue) };
                        let (r, _) = match &mat.roughness_path { Some(p) if p.exists() => load_texture(&self.device, &self.queue, p, false).unwrap_or_else(|_| default_roughness_texture(&self.device, &self.queue)), _ => default_roughness_texture(&self.device, &self.queue) };
                        let (a, _) = match &mat.ao_path { Some(p) if p.exists() => load_texture(&self.device, &self.queue, p, false).unwrap_or_else(|_| default_ao_texture(&self.device, &self.queue)), _ => default_ao_texture(&self.device, &self.queue) };
                        (b, new_view, r, a)
                    }
                    2 => {
                        let (b, _) = match &mat.base_color_path { Some(p) if p.exists() => load_texture(&self.device, &self.queue, p, false).unwrap_or_else(|_| white_texture(&self.device, &self.queue)), _ => white_texture(&self.device, &self.queue) };
                        let (n, _) = match &mat.normal_path { Some(p) if p.exists() => load_texture(&self.device, &self.queue, p, true).unwrap_or_else(|_| flat_normal_texture(&self.device, &self.queue)), _ => flat_normal_texture(&self.device, &self.queue) };
                        let (a, _) = match &mat.ao_path { Some(p) if p.exists() => load_texture(&self.device, &self.queue, p, false).unwrap_or_else(|_| default_ao_texture(&self.device, &self.queue)), _ => default_ao_texture(&self.device, &self.queue) };
                        (b, n, new_view, a)
                    }
                    _ => { // Slot 3 (AO)
                        let (b, _) = match &mat.base_color_path { Some(p) if p.exists() => load_texture(&self.device, &self.queue, p, false).unwrap_or_else(|_| white_texture(&self.device, &self.queue)), _ => white_texture(&self.device, &self.queue) };
                        let (n, _) = match &mat.normal_path { Some(p) if p.exists() => load_texture(&self.device, &self.queue, p, true).unwrap_or_else(|_| flat_normal_texture(&self.device, &self.queue)), _ => flat_normal_texture(&self.device, &self.queue) };
                        let (r, _) = match &mat.roughness_path { Some(p) if p.exists() => load_texture(&self.device, &self.queue, p, false).unwrap_or_else(|_| default_roughness_texture(&self.device, &self.queue)), _ => default_roughness_texture(&self.device, &self.queue) };
                        (b, n, r, new_view)
                    }
                };

                mat.bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("material_bg"), layout: &self.material_bgl,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&base_view) },
                        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&normal_view) },
                        wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&rough_view) },
                        wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&ao_view) },
                        wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(&new_sampler) },
                    ],
                });
                
                match slot { 
                    0 => mat.base_color_path = Some(path.to_path_buf()), 
                    1 => mat.normal_path = Some(path.to_path_buf()), 
                    2 => mat.roughness_path = Some(path.to_path_buf()), 
                    3 => mat.ao_path = Some(path.to_path_buf()), 
                    _ => {} 
                }
            }
        }
    }

    // --- FUNGSI BARU UNTUK HAPUS TEKSTUR ---
    pub fn clear_texture_slot(&mut self, material_index: usize, slot: usize) {
        if let Some(mat) = self.materials.get_mut(material_index) {
            match slot {
                0 => mat.base_color_path = None,
                1 => mat.normal_path = None,
                2 => mat.roughness_path = None,
                3 => mat.ao_path = None,
                _ => {}
            }

            let (base_view, _) = match &mat.base_color_path {
                Some(p) if p.exists() => load_texture(&self.device, &self.queue, p, false).unwrap_or_else(|_| white_texture(&self.device, &self.queue)),
                _ => white_texture(&self.device, &self.queue),
            };
            let (normal_view, _) = match &mat.normal_path {
                Some(p) if p.exists() => load_texture(&self.device, &self.queue, p, true).unwrap_or_else(|_| flat_normal_texture(&self.device, &self.queue)),
                _ => flat_normal_texture(&self.device, &self.queue),
            };
            let (rough_view, sampler) = match &mat.roughness_path {
                Some(p) if p.exists() => load_texture(&self.device, &self.queue, p, false).unwrap_or_else(|_| default_roughness_texture(&self.device, &self.queue)),
                _ => default_roughness_texture(&self.device, &self.queue),
            };
            let (ao_view, _) = match &mat.ao_path {
                Some(p) if p.exists() => load_texture(&self.device, &self.queue, p, false).unwrap_or_else(|_| default_ao_texture(&self.device, &self.queue)),
                _ => default_ao_texture(&self.device, &self.queue),
            };

            mat.bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("material_bg"), layout: &self.material_bgl,
                entries: &[
                    wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&base_view) },
                    wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&normal_view) },
                    wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&rough_view) },
                    wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&ao_view) },
                    wgpu::BindGroupEntry { binding: 4, resource: wgpu::BindingResource::Sampler(&sampler) },
                ],
            });
        }
    }

    pub fn get_texture_paths(&self) -> Vec<(Option<PathBuf>, Option<PathBuf>, Option<PathBuf>, Option<PathBuf>)> {
        self.materials.iter().map(|m| (m.base_color_path.clone(), m.normal_path.clone(), m.roughness_path.clone(), m.ao_path.clone())).collect()
    }

    pub fn apply_texture_paths(&mut self, paths: &[(Option<PathBuf>, Option<PathBuf>, Option<PathBuf>, Option<PathBuf>)]) {
        for (i, (base, norm, rough, ao)) in paths.iter().enumerate() {
            if let Some(p) = base { if p.exists() { self.update_texture_slot(i, 0, p); } }
            if let Some(p) = norm { if p.exists() { self.update_texture_slot(i, 1, p); } }
            if let Some(p) = rough { if p.exists() { self.update_texture_slot(i, 2, p); } }
            if let Some(p) = ao { if p.exists() { self.update_texture_slot(i, 3, p); } }
        }
    }

    pub fn render(
        &mut self, state: &AppState,
        shapes: Vec<egui::epaint::ClippedShape>,
        textures_delta: egui::TexturesDelta,
        egui_ctx: &egui::Context,
    ) -> Result<(), wgpu::SurfaceError> {
        let uniform = CameraUniform { view_proj: state.camera.view_proj().into(), camera_pos: state.camera.eye().into(), _padding: 0.0 };
        self.queue.write_buffer(&self.camera_buffer, 0, bytemuck::cast_slice(&[uniform]));

        let output = self.surface.get_current_texture()?;
        let view = output.texture.create_view(&Default::default());
        let mut encoder = self.device.create_command_encoder(&Default::default());
        
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("main_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view, resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.05, g: 0.06, b: 0.08, a: 1.0 }), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                timestamp_writes: None, occlusion_query_set: None,
            });

            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.camera_bind_group, &[]);
            for mesh in &self.meshes {
                if let Some(mat) = self.materials.get(mesh.material_index) {
                    pass.set_bind_group(1, &mat.bind_group, &[]);
                    pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
                    pass.set_index_buffer(mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..mesh.num_indices, 0, 0..1);
                }
            }

            pass.set_pipeline(&self.grid_pipeline);
            pass.set_bind_group(0, &self.camera_bind_group, &[]);
            pass.set_vertex_buffer(0, self.grid_vertex_buffer.slice(..));
            pass.draw(0..self.grid_vertex_count, 0..1);
        }

        let screen_descriptor = ScreenDescriptor { size_in_pixels: [self.config.width, self.config.height], pixels_per_point: egui_ctx.pixels_per_point() };
        for (id, image_delta) in &textures_delta.set { self.egui_renderer.update_texture(&self.device, &self.queue, *id, image_delta); }
        let paint_jobs = egui_ctx.tessellate(shapes, egui_ctx.pixels_per_point());
        self.egui_renderer.update_buffers(&self.device, &self.queue, &mut encoder, &paint_jobs, &screen_descriptor);

        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("egui_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view, resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None, timestamp_writes: None, occlusion_query_set: None,
            });
            let mut pass_static = pass.forget_lifetime();
            self.egui_renderer.render(&mut pass_static, &paint_jobs, &screen_descriptor);
        }

        for id in &textures_delta.free { self.egui_renderer.free_texture(id); }

        self.queue.submit(Some(encoder.finish()));
        output.present();
        Ok(())
    }
}

fn create_camera_bg(
    device: &wgpu::Device, layout: &wgpu::BindGroupLayout, buf: &wgpu::Buffer, env_view: &wgpu::TextureView, env_sampler: &wgpu::Sampler
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("camera_bg"), layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: buf.as_entire_binding() },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(env_view) },
            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(env_sampler) },
        ],
    })
}

fn create_depth(device: &wgpu::Device, w: u32, h: u32) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("depth"), size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
        mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Depth32Float, usage: wgpu::TextureUsages::RENDER_ATTACHMENT, view_formats: &[],
    });
    let view = tex.create_view(&Default::default());
    (tex, view)
}

fn load_texture(device: &wgpu::Device, queue: &wgpu::Queue, path: &Path, is_normal: bool) -> Result<(wgpu::TextureView, wgpu::Sampler), String> {
    let img = image::open(path).map_err(|e| format!("open {path:?}: {e}"))?.to_rgba8();
    let (w, h) = img.dimensions();
    if w == 0 || h == 0 { return Err("empty image".into()); }

    let format = if is_normal { wgpu::TextureFormat::Rgba8Unorm } else { wgpu::TextureFormat::Rgba8UnormSrgb };

    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("tex"), size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST, view_formats: &[],
    });
    queue.write_texture(
        wgpu::ImageCopyTexture { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        img.as_raw(), wgpu::ImageDataLayout { offset: 0, bytes_per_row: Some(4 * w), rows_per_image: Some(h) },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );

    let view = tex.create_view(&Default::default());
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear, mipmap_filter: wgpu::FilterMode::Linear,
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge, ..Default::default()
    });
    Ok((view, sampler))
}

fn make_1x1_texture(device: &wgpu::Device, queue: &wgpu::Queue, rgba: [u8; 4], is_normal: bool) -> (wgpu::TextureView, wgpu::Sampler) {
    let format = if is_normal { wgpu::TextureFormat::Rgba8Unorm } else { wgpu::TextureFormat::Rgba8UnormSrgb };
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: None, size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
        mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2, format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST, view_formats: &[],
    });
    queue.write_texture(
        wgpu::ImageCopyTexture { texture: &tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
        &rgba, wgpu::ImageDataLayout { offset: 0, bytes_per_row: Some(4), rows_per_image: Some(1) },
        wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
    );
    let view = tex.create_view(&Default::default());
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor::default());
    (view, sampler)
}

fn white_texture(device: &wgpu::Device, queue: &wgpu::Queue) -> (wgpu::TextureView, wgpu::Sampler) {
    make_1x1_texture(device, queue, [255, 255, 255, 255], false)
}

fn flat_normal_texture(device: &wgpu::Device, queue: &wgpu::Queue) -> (wgpu::TextureView, wgpu::Sampler) {
    make_1x1_texture(device, queue, [128, 128, 255, 255], true)
}

fn default_roughness_texture(device: &wgpu::Device, queue: &wgpu::Queue) -> (wgpu::TextureView, wgpu::Sampler) {
    make_1x1_texture(device, queue, [255, 255, 255, 255], false)
}

fn default_ao_texture(device: &wgpu::Device, queue: &wgpu::Queue) -> (wgpu::TextureView, wgpu::Sampler) {
    make_1x1_texture(device, queue, [255, 255, 255, 255], false)
}

fn default_env_texture(device: &wgpu::Device, queue: &wgpu::Queue) -> (wgpu::TextureView, wgpu::Sampler) {
    make_1x1_texture(device, queue, [200, 200, 200, 255], false)
}