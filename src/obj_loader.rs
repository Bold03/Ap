use std::path::{Path, PathBuf};

#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
}

#[derive(Clone)] // <--- TAMBAHAN
pub struct MeshData {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    pub material_index: usize,
}

#[derive(Clone)] // <--- TAMBAHAN
pub struct MaterialData {
    pub name: String,
    pub diffuse_path: Option<PathBuf>,
    pub normal_path: Option<PathBuf>,
    pub ao_path: Option<PathBuf>,
}

pub fn load_obj(path: &str) -> Result<(Vec<MeshData>, Vec<MaterialData>), String> {
    let obj_path = Path::new(path);
    let base_dir = obj_path.parent().unwrap_or_else(|| Path::new("."));

    let (models, mats) = tobj::load_obj(
        path,
        &tobj::LoadOptions {
            triangulate: true,
            single_index: true,
            ..Default::default()
        },
    )
    .map_err(|e| format!("OBJ parse error: {e}"))?;

    let mut material_datas: Vec<MaterialData> = Vec::new();
    if let Ok(mats) = mats {
        for m in mats {
            let diffuse = m.diffuse_texture.as_ref().map(|p| {
                let candidate = base_dir.join(p);
                if candidate.exists() { candidate } else { PathBuf::from(p) }
            });
            let normal = m.normal_texture.as_ref().map(|p| {
                let candidate = base_dir.join(p);
                if candidate.exists() { candidate } else { PathBuf::from(p) }
            });
            let ao = m.ambient_texture.as_ref().map(|p| {
                let candidate = base_dir.join(p);
                if candidate.exists() { candidate } else { PathBuf::from(p) }
            });

            material_datas.push(MaterialData {
                name: m.name,
                diffuse_path: diffuse,
                normal_path: normal,
                ao_path: ao,
            });
        }
    }
    if material_datas.is_empty() {
        material_datas.push(MaterialData {
            name: "default".into(),
            diffuse_path: None,
            normal_path: None,
            ao_path: None,
        });
    }

    let mut meshes = Vec::new();
    for model in models {
        let m = &model.mesh;
        let vcount = m.positions.len() / 3;
        if vcount == 0 || m.indices.is_empty() { continue; }

        let has_normals = m.normals.len() == vcount * 3;
        let has_uvs = m.texcoords.len() == vcount * 2;

        let mut vertices = Vec::with_capacity(vcount);
        for i in 0..vcount {
            vertices.push(Vertex {
                position: [m.positions[i * 3], m.positions[i * 3 + 1], m.positions[i * 3 + 2]],
                normal: if has_normals { [m.normals[i * 3], m.normals[i * 3 + 1], m.normals[i * 3 + 2]] } else { [0.0, 1.0, 0.0] },
                uv: if has_uvs { [m.texcoords[i * 2], m.texcoords[i * 2 + 1]] } else { [0.0, 0.0] },
            });
        }

        let mat_idx = m.material_id.unwrap_or(0).min(material_datas.len() - 1);
        meshes.push(MeshData {
            vertices,
            indices: m.indices.clone(),
            material_index: mat_idx,
        });
    }

    Ok((meshes, material_datas))
}