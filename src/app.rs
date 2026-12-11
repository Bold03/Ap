use cgmath::{Deg, Matrix4, Point3, Vector3, InnerSpace};
use std::path::PathBuf;
use crate::obj_loader::{MeshData, MaterialData}; // <--- Import data dari loader

pub struct OrbitCamera {
    pub target: Point3<f32>,
    pub distance: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub aspect: f32,
    pub fov_deg: f32,
    pub znear: f32,
    pub zfar: f32,
}

impl OrbitCamera {
    pub fn new() -> Self {
        Self {
            target: Point3::new(0.0, 0.0, 0.0),
            distance: 5.0, yaw: 0.0, pitch: -0.3, aspect: 16.0 / 9.0, fov_deg: 45.0, znear: 0.05, zfar: 500.0,
        }
    }

    pub fn rotate(&mut self, dx: f32, dy: f32) {
        self.yaw -= dx * 0.01;
        self.pitch = (self.pitch + dy * 0.01).clamp(-1.5, 1.5);
    }

    pub fn pan(&mut self, dx: f32, dy: f32) {
        let forward = (self.target - self.eye()).normalize();
        let right = forward.cross(Vector3::unit_y()).normalize();
        let up = right.cross(forward).normalize();
        let pan_speed = self.distance * 0.0015; 
        self.target -= right * (dx * pan_speed);
        self.target += up * (dy * pan_speed);
    }

    pub fn zoom(&mut self, delta: f32) {
        self.distance = (self.distance * (1.0 - delta * 0.1)).clamp(0.2, 200.0);
    }

    pub fn eye(&self) -> Point3<f32> {
        let dir = Vector3::new(
            self.pitch.cos() * self.yaw.sin(),
            self.pitch.sin(),
            self.pitch.cos() * self.yaw.cos(),
        );
        self.target + dir * self.distance
    }

    pub fn view_proj(&self) -> Matrix4<f32> {
        let view = Matrix4::look_at_rh(self.eye(), self.target, Vector3::unit_y());
        let proj = cgmath::perspective(Deg(self.fov_deg), self.aspect, self.znear, self.zfar);
        proj * view
    }
}

#[derive(PartialEq, Eq, Clone, Copy)]
pub enum DragMode {
    None,
    Orbit,
    Pan,
}

pub struct AppState {
    pub camera: OrbitCamera,
    pub drag_mode: DragMode,
    pub last_mouse: (f64, f64),
    pub model_path: Option<PathBuf>,
    pub selected_material: Option<usize>,
    pub current_model: Option<(Vec<MeshData>, Vec<MaterialData>)>, // <--- BARU: Simpan data CPU
}

impl AppState {
    pub fn new() -> Self {
        Self {
            camera: OrbitCamera::new(),
            drag_mode: DragMode::None,
            last_mouse: (0.0, 0.0),
            model_path: None,
            selected_material: None,
            current_model: None,
        }
    }
}