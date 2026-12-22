use openfo4_asset::{AssetLoader, Handle};
use openfo4_core::path::DataPathBuf;
use openfo4_core::record::RecordId;
use openfo4_esp::bstr::{BStr, ByteSlice};
use openfo4_esp::{RecordData, RecordKind};
use openfo4_nif::bgsm::Bgsm;

use crate::assets::data_file::DataFile;
use crate::assets::texture::{FileImageHandle, FileImageKey};
use crate::state::esp::EspLoader;
use crate::state::hardcoded::{
    PATH_LAND_TEXTURE_DEFAULT_DIFFUSE, PATH_LAND_TEXTURE_DEFAULT_NORMAL,
    PATH_LAND_TEXTURE_DEFAULT_SPEC_GLOSS,
};

#[derive(Clone, Debug)]
pub struct TerrainLayerMaterial {
    pub smoothness: f32,
    pub specular_strength: f32,
    pub diffuse_texture: Option<Handle<FileImageHandle>>,
    pub normal_texture: Option<Handle<FileImageHandle>>,
    pub smooth_spec_texture: Option<Handle<FileImageHandle>>,
}

pub async fn load_terrain_material_from_form(
    esp_loader: &EspLoader,
    loader: &AssetLoader,
    id: RecordId,
) -> Result<TerrainLayerMaterial, String> {
    let land_texture_record = esp_loader
        .lookup(Some(RecordKind::LandTexture), id)
        .await
        .map_err(|err| format!("invalid LandTexture record: {err}"))?;

    let land_texture = match land_texture_record.local.data {
        RecordData::LandTexture(data) => data,
        _ => todo!(),
    };

    let texture_set = esp_loader
        .resolve_form(land_texture.texture_set, land_texture_record.id)
        .unwrap();

    let texture_set = esp_loader
        .lookup(Some(RecordKind::TextureSet), texture_set)
        .await
        .map_err(|err| {
            format!(
                "invalid TextureSet {texture_set} in LandTexture {}: {err}",
                land_texture_record.id
            )
        })?;

    let texture_set = match texture_set.local.data {
        RecordData::TextureSet(set) => set,
        _ => todo!(),
    };

    let bgsm = match &texture_set.material {
        Some(path) => {
            let mut path = DataPathBuf::new(path);
            path.push_front("materials");

            let bgsm = loader.load::<DataFile<Bgsm>, _>(&path).await.unwrap();
            Some(bgsm)
        }
        None => None,
    };

    let diffuse_path = match &bgsm {
        Some(bgsm) => Some(BStr::new(bgsm.diffuse_texture.as_bytes())),
        None => match &texture_set.diffuse_texture {
            Some(path) => Some(path.as_bstr()),
            None => None,
        },
    }
    .map(|path| {
        let mut path = DataPathBuf::new(path);
        path.push_front("textures");
        path
    });

    let normal_path = match &bgsm {
        Some(bgsm) => Some(BStr::new(bgsm.normal_texture.as_bytes())),
        None => match &texture_set.normal_texture {
            Some(path) => Some(path.as_bstr()),
            None => None,
        },
    }
    .map(|path| {
        let mut path = DataPathBuf::new(path);
        path.push_front("textures");
        path
    });

    let smooth_spec_path = match &bgsm {
        Some(bgsm) => Some(BStr::new(bgsm.smooth_spec_texture.as_bytes())),
        None => match &texture_set.smooth_spec_texture {
            Some(path) => Some(path.as_bstr()),
            None => None,
        },
    }
    .map(|path| {
        let mut path = DataPathBuf::new(path);
        path.push_front("textures");
        path
    });

    let diffuse_texture = match &diffuse_path {
        Some(path) => Some(
            loader
                .load::<FileImageHandle, _>(&FileImageKey {
                    path: path.clone(),
                    force_srgb: Some(true),
                })
                .await
                .unwrap(),
        ),
        None => None,
    };
    let normal_texture = match &normal_path {
        Some(path) => Some(
            loader
                .load::<FileImageHandle, _>(&FileImageKey {
                    path: path.clone(),
                    force_srgb: None,
                })
                .await
                .unwrap(),
        ),
        None => None,
    };
    let smooth_spec_texture = match &smooth_spec_path {
        Some(path) => Some(
            loader
                .load::<FileImageHandle, _>(&FileImageKey {
                    path: path.clone(),
                    force_srgb: None,
                })
                .await
                .unwrap(),
        ),
        None => None,
    };

    let smoothness = bgsm.as_ref().map(|v| v.smoothness).unwrap_or(1.0);
    let specular_strength = bgsm.as_ref().map(|v| v.specular_strength).unwrap_or(1.0);

    Ok(TerrainLayerMaterial {
        smoothness,
        specular_strength,
        diffuse_texture,
        normal_texture,
        smooth_spec_texture,
    })
}

pub async fn load_default_terrain_material(loader: &AssetLoader) -> TerrainLayerMaterial {
    let diffuse_texture = loader
        .load::<FileImageHandle, _>(&FileImageKey {
            path: PATH_LAND_TEXTURE_DEFAULT_DIFFUSE.to_owned(),
            force_srgb: Some(true),
        })
        .await
        .unwrap();
    let normal_texture = loader
        .load::<FileImageHandle, _>(&FileImageKey {
            path: PATH_LAND_TEXTURE_DEFAULT_NORMAL.to_owned(),
            force_srgb: None,
        })
        .await
        .unwrap();
    let smooth_spec_texture = loader
        .load::<FileImageHandle, _>(&FileImageKey {
            path: PATH_LAND_TEXTURE_DEFAULT_SPEC_GLOSS.to_owned(),
            force_srgb: None,
        })
        .await
        .unwrap();

    TerrainLayerMaterial {
        smoothness: 1.0,
        specular_strength: 1.0,
        diffuse_texture: Some(diffuse_texture),
        normal_texture: Some(normal_texture),
        smooth_spec_texture: Some(smooth_spec_texture),
    }
}
