import math
import pytest
import tgg_hsd


def test_author_model_roundtrip_and_safety():
    g = tgg_hsd.BlockGraph()

    # Build a 4x4 RGBA8 texture, material, TObj, MObj, enveloped PObj, DObj, and 2-joint JObj tree.
    rgba = bytes([255, 128, 64, 255] * (4 * 4))
    img_blk, tlut_blk = g.add_image(rgba, 4, 4, tgg_hsd.TextureFormat.RGBA8)
    assert tlut_blk is None

    tobj_blk = g.add_tobj(0, 4, 1, 1, 0x0004_0000, 1.0, image_block=img_blk)
    mat = tgg_hsd.Material(diffuse=(255, 255, 255, 255), alpha=1.0, shininess=32.0)
    mat_blk = g.add_material(mat)
    mobj_blk = g.add_mobj(0x0000_0014, tobj_block=tobj_blk, material_block=mat_blk)

    child_jobj = g.add_jobj(0, translation=(0.0, 5.0, 0.0))
    root_jobj = g.add_jobj(0, child_block=child_jobj)

    verts = [
        tgg_hsd.MeshVertex((0.0, 0.0, 0.0), normal=(0.0, 0.0, 1.0), tex0=(0.0, 0.0), envelope_index=0),
        tgg_hsd.MeshVertex((1.0, 0.0, 0.0), normal=(0.0, 0.0, 1.0), tex0=(1.0, 0.0), envelope_index=0),
        tgg_hsd.MeshVertex((0.0, 1.0, 0.0), normal=(0.0, 0.0, 1.0), tex0=(0.0, 1.0), envelope_index=1),
    ]
    pobj_blk = g.build_pobj(
        verts,
        [(0, 1, 2)],
        envelopes=[[(root_jobj, 1.0)], [(root_jobj, 0.5), (child_jobj, 0.5)]],
    )
    dobj_blk = g.add_dobj(mobj_block=mobj_blk, pobj_block=pobj_blk)
    g.set_reloc(root_jobj, 0x10, dobj_blk, 0)
    g.set_root("TestModel_joint", root_jobj)

    raw = g.to_bytes()
    dat = tgg_hsd.DatFile.parse(raw)
    root = dat.root("TestModel_joint")
    assert root is not None

    jobj = dat.parse_jobj(root.data_offset)
    assert jobj.dobj_ptr is not None
    dobj = dat.parse_dobj(jobj.dobj_ptr)
    assert dobj.mobj_ptr is not None and dobj.pobj_ptr is not None

    mobj = dat.parse_mobj(dobj.mobj_ptr)
    assert mobj.tobj_ptr is not None
    tobj = dat.parse_tobj(mobj.tobj_ptr)
    assert tobj.image is not None
    decoded_rgba = dat.decode_image(tobj.image, tobj.tlut)
    assert decoded_rgba == rgba

    pobj = dat.parse_pobj(dobj.pobj_ptr)
    envs = pobj.envelopes(dat)
    assert len(envs) == 2
    assert len(envs[1].weights) == 2

    mesh = dat.decode_pobj_mesh(pobj)
    assert len(mesh.positions) == 3
    assert mesh.triangles == [(0, 1, 2)]
    assert mesh.pn_mtx_indices == [0, 0, 3]

    # Replace image with CI4 + RGB565 palette and check MEP-1 cosmetic safety.
    g2 = dat.to_block_graph()
    assert tobj.image_ptr is not None
    new_rgba = bytes([0, 255, 0, 255] * (4 * 4))
    g2.replace_image(tobj.image_ptr, new_rgba, 4, 4, tgg_hsd.TextureFormat.RGBA8)
    g2.gc_unreachable()
    modded = g2.to_bytes()

    verdict = tgg_hsd.check_costume(raw, modded)
    assert verdict.is_cosmetic
    assert verdict.kind == tgg_hsd.SafetyVerdictKind.Cosmetic

    # Moving a bone must fail MEP-1 as Gameplay.
    g3 = dat.to_block_graph()
    g3.set_jobj_transform(root.data_offset, (0.0, 0.0, 0.0), (1.0, 1.0, 1.0), (10.0, 0.0, 0.0))
    bad = g3.to_bytes()
    bad_verdict = tgg_hsd.check_costume(raw, bad)
    assert not bad_verdict.is_cosmetic
    assert bad_verdict.kind == tgg_hsd.SafetyVerdictKind.Gameplay
    assert bad_verdict.reason is not None


def test_fobj_figatree_and_aj_bank():
    keys = [
        tgg_hsd.Keyframe(0.0, 0.0, 0.0, tgg_hsd.Interpolation.Linear),
        tgg_hsd.Keyframe(10.0, 2.5, 0.0, tgg_hsd.Interpolation.Linear),
    ]
    enc = tgg_hsd.encode_keyframes(keys)
    decoded = tgg_hsd.decode_keyframes(enc.data, enc.frac_value, enc.frac_slope, 0.0)
    assert len(decoded) == 2
    assert math.isclose(tgg_hsd.evaluate_track(decoded, 5.0), 1.25, abs_tol=1e-2)

    g = tgg_hsd.BlockGraph()
    ft_blk = g.add_figa_tree(10.0, [[(5, 0, keys)]])
    g.set_root("TestAnim_figatree", ft_blk)
    anim_dat = g.to_bytes()

    # Build a FighterAjBank via round-trip bytes (aligned mini-DATs).
    pad = (-len(anim_dat)) % 32
    raw_bank = anim_dat + bytes([0xFF] * pad)
    bank = tgg_hsd.FighterAjBank.parse(raw_bank)
    assert bank.symbols == ["TestAnim_figatree"]
    assert len(bank) == 1

    embedded = bank.parse_dat("TestAnim_figatree")
    assert embedded is not None
    ft_root = embedded.root("TestAnim_figatree")
    assert ft_root is not None
    ft = embedded.parse_figa_tree(ft_root.data_offset)
    assert len(ft.tracks) == 1
    assert len(ft.tracks[0].decode_keyframes(embedded)) == 2

    rebuilt, layout = bank.to_bytes()
    assert len(layout) == 1
    assert layout[0][0] == "TestAnim_figatree"
    assert len(tgg_hsd.FighterAjBank.parse(rebuilt)) == 1


def test_parse_errors_raise_value_error():
    with pytest.raises(ValueError):
        tgg_hsd.DatFile.parse(b"bad")
