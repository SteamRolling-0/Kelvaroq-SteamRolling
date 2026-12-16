//! Root constants use the first scalar registers. Keep their order, including
//! the optional zero word, and remap every view to its serialized index.

use super::Stage;
use windows::Win32::Graphics::Direct3D12::*;

pub(super) fn reorder(params: &mut [D3D12_ROOT_PARAMETER1]) -> Vec<u32> {
    let mut next = 0;
    let mut positions: Vec<u32> = (0..params.len() as u32).collect();
    for at in 0..params.len() {
        if params[at].ParameterType == D3D12_ROOT_PARAMETER_TYPE_32BIT_CONSTANTS {
            params[next..=at].rotate_right(1);
            positions[next..=at].rotate_right(1);
            next += 1;
        }
    }
    let mut indices = vec![0; positions.len()];
    for (new, old) in positions.into_iter().enumerate() {
        indices[old as usize] = new as u32;
    }
    indices
}

pub(super) fn prepare(
    params: &mut [D3D12_ROOT_PARAMETER1],
    stages: &mut [Stage],
    compute: bool,
    mesh: bool,
    graphics: Option<&super::GraphicsState>,
) -> D3D12_ROOT_SIGNATURE_FLAGS {
    prioritize(params, stages);
    let rectangles = graphics.is_some_and(|s| s.topology.0 == super::RECTANGLES);
    deny_absent(compute, mesh, stages.len() > 1, rectangles)
}

fn prioritize(params: &mut [D3D12_ROOT_PARAMETER1], stages: &mut [Stage]) {
    if stages.len() < 2 {
        return;
    }
    let indices = reorder(params);
    for stage in stages {
        if let Some((index, _)) = &mut stage.user_data {
            *index = indices[*index as usize];
        }
        for views in [
            &mut stage.root_cbvs,
            &mut stage.root_srvs,
            &mut stage.root_uavs,
        ] {
            for (_, index) in views {
                *index = indices[*index as usize];
            }
        }
        for index in &mut stage.direct_cbvs {
            *index = indices[*index as usize];
        }
    }
}

pub(super) fn deny_absent(
    compute: bool,
    mesh: bool,
    pixel: bool,
    rectangles: bool,
) -> D3D12_ROOT_SIGNATURE_FLAGS {
    let mut flags = D3D12_ROOT_SIGNATURE_FLAG_DENY_HULL_SHADER_ROOT_ACCESS
        | D3D12_ROOT_SIGNATURE_FLAG_DENY_DOMAIN_SHADER_ROOT_ACCESS
        | D3D12_ROOT_SIGNATURE_FLAG_DENY_AMPLIFICATION_SHADER_ROOT_ACCESS;
    if compute || mesh {
        flags |= D3D12_ROOT_SIGNATURE_FLAG_DENY_VERTEX_SHADER_ROOT_ACCESS;
    }
    if !mesh {
        flags |= D3D12_ROOT_SIGNATURE_FLAG_DENY_MESH_SHADER_ROOT_ACCESS;
    }
    if !pixel {
        flags |= D3D12_ROOT_SIGNATURE_FLAG_DENY_PIXEL_SHADER_ROOT_ACCESS;
    }
    if !rectangles || mesh || compute {
        flags |= D3D12_ROOT_SIGNATURE_FLAG_DENY_GEOMETRY_SHADER_ROOT_ACCESS;
    }
    flags
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn amdxc_root_visibility_preserves_active_stages() {
        let vs = D3D12_ROOT_SIGNATURE_FLAG_DENY_VERTEX_SHADER_ROOT_ACCESS;
        let ps = D3D12_ROOT_SIGNATURE_FLAG_DENY_PIXEL_SHADER_ROOT_ACCESS;
        let ms = D3D12_ROOT_SIGNATURE_FLAG_DENY_MESH_SHADER_ROOT_ACCESS;
        let gs = D3D12_ROOT_SIGNATURE_FLAG_DENY_GEOMETRY_SHADER_ROOT_ACCESS;
        let rectangles = deny_absent(false, false, true, true);
        assert_eq!(rectangles & (vs | ps | ms | gs), ms);
        let mesh = deny_absent(false, true, false, false);
        assert_eq!(mesh & (vs | ps | ms | gs), vs | ps | gs);
        let cs = deny_absent(true, false, false, false);
        assert_eq!(cs & (vs | ps | ms | gs), vs | ps | ms | gs);
    }
}
