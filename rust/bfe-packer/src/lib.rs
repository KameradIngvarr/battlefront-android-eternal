#![cfg_attr(not(target_os = "android"), forbid(unsafe_code))]

pub mod embedded;
pub mod hud_upscale;
pub mod pack_writer;
pub mod pipeline;

#[cfg(target_os = "android")]
pub mod jni_bridge;

#[cfg(test)]
mod tests {
    use super::hud_upscale::upscale_hud;
    use super::pack_writer::{export_pack, ExportInput};
    use super::pipeline::detect_game_install;
    use bfe_content::layout::SWBF2_PREPARE_STATE_FILE;
    use bfe_content::prepare::checkout_content_version;
    use bfe_family::GameFamily;
    use std::fs;
    use std::path::Path;
    use tempfile::TempDir;

    fn write_tiny_rgba_png(path: &Path) {
        if let Some(p) = path.parent() {
            fs::create_dir_all(p).unwrap();
        }
        let file = fs::File::create(path).unwrap();
        let mut enc = png::Encoder::new(file, 2, 2);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        let mut writer = enc.write_header().unwrap();
        let data = [
            255, 0, 0, 255, 0, 255, 0, 128, 0, 0, 255, 255, 255, 255, 255, 0,
        ];
        writer.write_image_data(&data).unwrap();
    }

    fn populate_swbf1_tree(dir: &Path, duplicate_payload: &[u8]) {
        let ver = checkout_content_version().unwrap();
        fs::create_dir_all(dir.join("common/textures")).unwrap();
        fs::create_dir_all(dir.join("maps/bes1")).unwrap();
        fs::create_dir_all(dir.join("sides/rep")).unwrap();
        fs::create_dir_all(dir.join("audio")).unwrap();

        fs::write(
            dir.join("common/common.json"),
            r#"{"textures":{"hud_test":"textures/hud_test.png"},"fonts":{},"rasterHud":[]}"#,
        )
        .unwrap();
        write_tiny_rgba_png(&dir.join("common/textures/hud_test.png"));
        fs::write(dir.join("maps/bes1/map.json"), r#"{"id":"bes1"}"#).unwrap();
        fs::write(dir.join("maps/bes1/dup_a.bin"), duplicate_payload).unwrap();
        fs::write(dir.join("sides/rep/dup_b.bin"), duplicate_payload).unwrap();

        let state = serde_json::json!({
            "version": ver.state,
            "mapImportVersion": ver.maps,
            "muzzleVersion": ver.sides,
            "commonVersion": ver.common,
            "complete": true,
            "failed": [],
            "skipped": []
        });
        fs::write(dir.join(".prepare.json"), serde_json::to_vec(&state).unwrap()).unwrap();
    }

    fn populate_swbf2_tree(dir: &Path) {
        let ver = checkout_content_version().unwrap();
        fs::create_dir_all(dir.join("common")).unwrap();
        fs::create_dir_all(dir.join("maps/cor1")).unwrap();
        fs::create_dir_all(dir.join("scripts")).unwrap();

        fs::write(dir.join("common/common.json"), r#"{"textures":{}}"#).unwrap();
        fs::write(dir.join("maps/cor1/map.json"), r#"{"id":"cor1"}"#).unwrap();
        fs::write(dir.join("scripts/init.luac"), b"\x1bLuaQtest").unwrap();

        let mut payload = serde_json::json!({
            "family": "swbf2",
            "swbf2Version": 15,
            "complete": true,
            "version": ver.state,
            "mapImportVersion": ver.maps,
            "muzzleVersion": ver.sides,
            "commonVersion": ver.common
        });
        if let Some(obj) = payload.as_object_mut() {
            obj.insert("failed".into(), serde_json::json!([]));
            obj.insert("skipped".into(), serde_json::json!([]));
        }
        fs::write(
            dir.join(SWBF2_PREPARE_STATE_FILE),
            serde_json::to_vec(&payload).unwrap(),
        )
        .unwrap();
    }

    #[test]
    fn hud_upscale_writes_valid_webp_and_manifest() {
        let tmp = TempDir::new().unwrap();
        let common = tmp.path().join("common");
        populate_swbf1_tree(tmp.path(), b"hello");
        let count = upscale_hud(&common, 4).unwrap();
        assert_eq!(count, 1);
        let manifest: serde_json::Value =
            serde_json::from_slice(&fs::read(common.join("raster-hud/manifest.json")).unwrap())
                .unwrap();
        assert_eq!(manifest["version"], 1);
        assert_eq!(manifest["scale"], 4);
        let fname = manifest["textures"]["textures/hud_test.png"]["file"]
            .as_str()
            .unwrap();
        let webp_bytes = fs::read(common.join("raster-hud").join(fname)).unwrap();
        assert_eq!(&webp_bytes[..4], b"RIFF");
        assert_eq!(&webp_bytes[8..12], b"WEBP");
    }

    #[test]
    fn pack_writer_round_trips_swbf1_swbf2_and_dual_v2_against_bfe_desktop() {
        let tmp = TempDir::new().unwrap();
        let swbf1 = tmp.path().join("prep1");
        let swbf2 = tmp.path().join("prep2/.content");
        populate_swbf1_tree(&swbf1, b"identical-shared-bytes-12345");
        populate_swbf2_tree(&swbf2);

        // Single SWBF1 (v1)
        let p1 = tmp.path().join("swbf1.bfepack");
        let s1 = export_pack(
            &[ExportInput {
                family: GameFamily::Swbf1,
                prepared_dir: swbf1.clone(),
            }],
            &p1,
            None,
            |_, _, _, _| Ok(()),
        )
        .unwrap();
        assert_eq!(s1.games, vec![GameFamily::Swbf1]);
        let insp1 = bfe_desktop::pack::inspect_pack(&p1).unwrap();
        assert_eq!(insp1.games.len(), 1);
        assert_eq!(insp1.games[0].family, GameFamily::Swbf1);
        assert_eq!(insp1.games[0].maps, vec!["bes1"]);

        // Full import verification for SWBF1 pack through bfe-desktop importer.
        let import_dest = tmp.path().join("imported_swbf1");
        let imp = bfe_desktop::pack::import_pack_with_progress(&p1, &import_dest, None, None, |_| Ok(())).unwrap();
        assert_eq!(imp.games.len(), 1);
        assert_eq!(imp.games[0].family, GameFamily::Swbf1);
        assert_eq!(
            fs::read(imp.content_dir.join("maps/bes1/dup_a.bin")).unwrap(),
            b"identical-shared-bytes-12345"
        );
        assert_eq!(
            fs::read(imp.content_dir.join("sides/rep/dup_b.bin")).unwrap(),
            b"identical-shared-bytes-12345"
        );

        // Single SWBF2 (v1)
        let p2 = tmp.path().join("swbf2.bfepack");
        export_pack(
            &[ExportInput {
                family: GameFamily::Swbf2,
                prepared_dir: swbf2.clone(),
            }],
            &p2,
            None,
            |_, _, _, _| Ok(()),
        )
        .unwrap();
        let insp2 = bfe_desktop::pack::inspect_pack(&p2).unwrap();
        assert_eq!(insp2.games.len(), 1);
        assert_eq!(insp2.games[0].family, GameFamily::Swbf2);
        assert_eq!(insp2.games[0].maps, vec!["cor1"]);

        // Dual SWBF1 + SWBF2 (v2)
        let pboth = tmp.path().join("both.bfepack");
        export_pack(
            &[
                ExportInput {
                    family: GameFamily::Swbf1,
                    prepared_dir: swbf1,
                },
                ExportInput {
                    family: GameFamily::Swbf2,
                    prepared_dir: swbf2,
                },
            ],
            &pboth,
            None,
            |_, _, _, _| Ok(()),
        )
        .unwrap();
        let insp_both = bfe_desktop::pack::inspect_pack(&pboth).unwrap();
        assert_eq!(insp_both.games.len(), 2);
        assert_eq!(insp_both.games[0].family, GameFamily::Swbf1);
        assert_eq!(insp_both.games[1].family, GameFamily::Swbf2);
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    #[test]
    fn case_variants_import_when_their_bytes_also_match_an_unrelated_path() {
        let tmp = TempDir::new().unwrap();
        let prepared_dir = tmp.path().join("prepared");
        let bytes = b"shared texture";
        populate_swbf1_tree(&prepared_dir, bytes);
        let first = "maps/bes1/Texture.bin";
        let variant = "maps/bes1/texture.bin";
        fs::write(prepared_dir.join("common/textures/first.bin"), bytes).unwrap();
        fs::write(prepared_dir.join(first), bytes).unwrap();
        fs::write(prepared_dir.join(variant), bytes).unwrap();

        let inputs = [ExportInput {
            family: GameFamily::Swbf1,
            prepared_dir,
        }];
        let output = tmp.path().join("case-variants.bfepack");
        export_pack(&inputs, &output, None, |_, _, _, _| Ok(())).unwrap();
        let imported = bfe_desktop::pack::import_pack_with_progress(
            &output,
            &tmp.path().join("imported"),
            None,
            None,
            |_| Ok(()),
        )
        .unwrap();
        assert_eq!(fs::read(imported.content_dir.join(first)).unwrap(), bytes);
        assert_eq!(fs::read(imported.content_dir.join(variant)).unwrap(), bytes);

        fs::write(inputs[0].prepared_dir.join(variant), b"other texture!").unwrap();
        assert_eq!(fs::read(inputs[0].prepared_dir.join(first)).unwrap(), bytes);
        let error = export_pack(&inputs, &output, None, |_, _, _, _| Ok(())).unwrap_err();
        assert!(error.contains("Conflicting case variants"), "{error}");
        assert!(error.contains(first) && error.contains(variant), "{error}");
        bfe_desktop::pack::inspect_pack(&output).unwrap();
    }

    #[test]
    fn detect_game_install_distinguishes_swbf1_and_swbf2_from_any_depth() {
        let tmp = TempDir::new().unwrap();
        let root1 = tmp.path().join("SWBF1");
        let lvl1 = root1.join("GameData/Data/_LVL_PC");
        fs::create_dir_all(lvl1.join("SIDE")).unwrap();
        fs::write(lvl1.join("common.lvl"), b"").unwrap();
        fs::write(lvl1.join("shell.lvl"), b"").unwrap();

        let root2 = tmp.path().join("SWBF2");
        let lvl2 = root2.join("gamedata/data/_lvl_pc");
        fs::create_dir_all(lvl2.join("side")).unwrap();
        fs::write(lvl2.join("common.lvl"), b"").unwrap();
        fs::write(lvl2.join("shell.lvl"), b"").unwrap();
        fs::write(lvl2.join("mission.lvl"), b"").unwrap();
        fs::write(lvl2.join("ingame.lvl"), b"").unwrap();

        for probe in [&root1, &root1.join("GameData"), &lvl1] {
            let det = detect_game_install(probe).unwrap();
            assert_eq!(det.family, GameFamily::Swbf1);
        }
        for probe in [&root2, &root2.join("gamedata"), &lvl2] {
            let det = detect_game_install(probe).unwrap();
            assert_eq!(det.family, GameFamily::Swbf2);
        }
    }
}
