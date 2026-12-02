import math
import pytest
import tgg_hsd


def test_enum_conversion_and_flags():
    assert tgg_hsd.TextureFormat(14) == tgg_hsd.TextureFormat.CMPR
    assert tgg_hsd.TextureFormat.from_int(6) == tgg_hsd.TextureFormat.RGBA8
    assert int(tgg_hsd.TextureFormat.CMPR) == 14
    assert tgg_hsd.PaletteFormat(2) == tgg_hsd.PaletteFormat.RGB5A3
    assert tgg_hsd.Interpolation(2) == tgg_hsd.Interpolation.Linear
    assert tgg_hsd.SafetyVerdictKind(0) == tgg_hsd.SafetyVerdictKind.Cosmetic

    with pytest.raises(ValueError):
        tgg_hsd.TextureFormat(99)

    assert tgg_hsd.PObjType.ENVELOPE == 0x2000
    assert tgg_hsd.PObjFlags.CULLBACK == 0x8000
    assert tgg_hsd.JObjFlags.HIDDEN == (1 << 4)
    assert tgg_hsd.MObjRenderFlags.XLU == (1 << 30)
    assert tgg_hsd.TObjFlags.COLORMAP_MODULATE == (4 << 16)
    assert tgg_hsd.WrapMode.REPEAT == 1


def test_author_model_roundtrip_and_safety():
    g = tgg_hsd.BlockGraph()

    # Build a 4x4 RGBA8 texture, PEDesc, TObjTevDesc, TObj, MObj, enveloped PObj, DObj, and 2-joint JObj tree.
    rgba = bytes([255, 128, 64, 255] * (4 * 4))
    img_blk, tlut_blk = g.add_image(rgba, 4, 4, tgg_hsd.TextureFormat.RGBA8)
    assert tlut_blk is None

    tev_blk = g.add_tobj_tev_desc(tgg_hsd.TObjTevDesc(konst=(255, 128, 64, 255), active=0xC000_000F))
    tobj_blk = g.add_tobj(
        0,
        4,
        tgg_hsd.WrapMode.REPEAT,
        tgg_hsd.WrapMode.MIRROR,
        tgg_hsd.TObjFlags.COLORMAP_MODULATE,
        1.0,
        image_block=img_blk,
        scale=(2.0, 2.0, 1.0),
        repeat_s=2,
        repeat_t=3,
        tev_block=tev_blk,
    )
    mat = tgg_hsd.Material(diffuse=(255, 255, 255, 255), alpha=1.0, shininess=32.0)
    mat_blk = g.add_material(mat)
    pe_blk = g.add_pe_desc(tgg_hsd.PEDesc(flags=0x03, ref0=128, blend_mode=1))
    mobj_blk = g.add_mobj(
        tgg_hsd.MObjRenderFlags.DIFFUSE | tgg_hsd.MObjRenderFlags.TEX0,
        tobj_block=tobj_blk,
        material_block=mat_blk,
        pe_desc_block=pe_blk,
    )

    child_jobj = g.add_jobj(0, translation=(0.0, 5.0, 0.0))
    root_jobj = g.add_jobj(0, child_block=child_jobj)

    verts = [
        tgg_hsd.MeshVertex(
            (0.0, 0.0, 0.0),
            normal=(0.0, 0.0, 1.0),
            tex0=(0.0, 0.0),
            tex1=(0.25, 0.25),
            color0=(255, 0, 0, 255),
            color1=(0, 255, 0, 255),
            envelope_index=0,
        ),
        tgg_hsd.MeshVertex(
            (1.0, 0.0, 0.0),
            normal=(0.0, 0.0, 1.0),
            tex0=(1.0, 0.0),
            tex1=(0.75, 0.25),
            color0=(255, 255, 255, 255),
            color1=(0, 0, 255, 255),
            envelope_index=0,
        ),
        tgg_hsd.MeshVertex(
            (0.0, 1.0, 0.0),
            normal=(0.0, 0.0, 1.0),
            tex0=(0.0, 1.0),
            tex1=(0.25, 0.75),
            color0=(0, 0, 255, 255),
            color1=(255, 255, 0, 255),
            envelope_index=1,
        ),
    ]
    pobj_blk = g.build_pobj(
        verts,
        [(0, 1, 2)],
        envelopes=[[(root_jobj, 1.0)], [(root_jobj, 0.5), (child_jobj, 0.5)]],
        cull_flags=tgg_hsd.PObjFlags.CULLBACK,
    )
    dobj_blk = g.add_dobj(mobj_block=mobj_blk, pobj_block=pobj_blk)
    g.set_reloc(root_jobj, 0x10, dobj_blk, 0)
    g.set_root("TestModel_joint", root_jobj)

    raw = g.to_bytes()
    dat = tgg_hsd.DatFile.parse(raw)
    assert [r.name for r in dat.model_roots()] == ["TestModel_joint"]
    root = dat.root("TestModel_joint")
    assert root is not None

    jobj = dat.parse_jobj(root.data_offset)
    assert jobj.dobj_ptr is not None
    assert jobj.inverse_bind_matrix(dat) is None
    dobj = dat.parse_dobj(jobj.dobj_ptr)
    assert dobj.mobj_ptr is not None and dobj.pobj_ptr is not None

    mobj = dat.parse_mobj(dobj.mobj_ptr)
    assert mobj.tobj_ptr is not None
    assert mobj.pe_desc is not None and mobj.pe_desc.ref0 == 128
    tobj = dat.parse_tobj(mobj.tobj_ptr)
    assert tobj.scale == (2.0, 2.0, 1.0)
    assert (tobj.repeat_s, tobj.repeat_t) == (2, 3)
    assert tobj.tev_desc is not None and tobj.tev_desc.konst == (255, 128, 64, 255)
    assert tobj.image is not None
    assert tobj.image.format == tgg_hsd.TextureFormat.RGBA8
    assert tobj.image.format == 6
    assert tobj.image.format_name == "RGBA8"
    decoded_rgba = dat.decode_image(tobj.image, tobj.tlut)
    assert decoded_rgba == rgba

    pobj = dat.parse_pobj(dobj.pobj_ptr)
    assert pobj.pobj_type == tgg_hsd.PObjType.ENVELOPE
    envs = pobj.envelopes(dat)
    assert len(envs) == 2
    assert len(envs[1].weights) == 2

    mesh = dat.decode_pobj_mesh(pobj)
    assert len(mesh.positions) == 3
    assert mesh.triangles == [(0, 1, 2)]
    assert mesh.pn_mtx_indices == [0, 0, 3]
    assert mesh.envelope_indices == [0, 0, 1]
    assert mesh.tex_coord_mask == 0b11
    assert mesh.tex_coords_1[0] == (0.25, 0.25)
    assert mesh.tex_coords(1)[1] == (0.75, 0.25)
    assert mesh.has_color0 and mesh.has_color1
    assert mesh.colors_1[0] == (0.0, 1.0, 0.0, 1.0)

    # Passing ImageDesc.format (or raw int) directly into replace_image works without workarounds.
    g2 = dat.to_block_graph()
    assert tobj.image_ptr is not None
    new_rgba = bytes([0, 255, 0, 255] * (4 * 4))
    g2.replace_image(tobj.image_ptr, new_rgba, 4, 4, tobj.image.format)
    g2.gc_unreachable()
    modded = g2.to_bytes()

    verdict = tgg_hsd.check_costume(raw, modded)
    assert verdict.is_cosmetic
    assert verdict.kind == tgg_hsd.SafetyVerdictKind.Cosmetic

    # Typed pointer mutators can clear DObj cleanly without raw offsets.
    g_clear = dat.to_block_graph()
    g_clear.set_jobj_dobj(root.data_offset, None)
    cleared_dat = tgg_hsd.DatFile.parse(g_clear.to_bytes())
    assert cleared_dat.parse_jobj(cleared_dat.roots[0].data_offset).dobj_ptr is None

    # Moving a bone must fail MEP-1 as Gameplay.
    g3 = dat.to_block_graph()
    g3.set_jobj_transform(root.data_offset, (0.0, 0.0, 0.0), (1.0, 1.0, 1.0), (10.0, 0.0, 0.0))
    bad = g3.to_bytes()
    bad_verdict = tgg_hsd.check_costume(raw, bad)
    assert not bad_verdict.is_cosmetic
    assert bad_verdict.kind == tgg_hsd.SafetyVerdictKind.Gameplay
    assert bad_verdict.reason is not None

    # Clean-room MEP-1 FingerprintBundle round-trip and offline verification.
    bundle = tgg_hsd.FingerprintBundle()
    bundle.add_costume("PlTest.dat", raw)
    assert bundle.entry_count == 1
    encoded = bundle.to_bytes()
    assert encoded[:4] == b"MEP1"
    loaded = tgg_hsd.FingerprintBundle.from_bytes(encoded)
    assert loaded.verify_file("pltest.dat", modded).is_cosmetic
    bad_offline = loaded.verify_file("pltest.dat", bad)
    assert bad_offline.kind == tgg_hsd.SafetyVerdictKind.Gameplay
    matched = loaded.verify_by_roots(modded)
    assert matched is not None
    assert matched[0] == "pltest"
    assert matched[1].is_cosmetic


def test_build_pobj_chain_and_skin_bind_joint():
    g = tgg_hsd.BlockGraph()
    joints = [g.add_jobj(0) for _ in range(14)]
    envs = [[(j, 1.0)] for j in joints]
    verts = []
    tris = []
    for i in range(14):
        base = len(verts)
        verts.append(tgg_hsd.MeshVertex((float(i), 0.0, 0.0), envelope_index=i))
        verts.append(tgg_hsd.MeshVertex((float(i) + 1.0, 0.0, 0.0), envelope_index=i))
        verts.append(tgg_hsd.MeshVertex((float(i), 1.0, 0.0), envelope_index=i))
        tris.append((base, base + 1, base + 2))
    head_pobj = g.build_pobj_chain(verts, tris, envelopes=envs)
    g.set_root("Chain_pobj", head_pobj)

    skin_pobj = g.build_pobj(
        [
            tgg_hsd.MeshVertex((0.0, 0.0, 0.0)),
            tgg_hsd.MeshVertex((1.0, 0.0, 0.0)),
            tgg_hsd.MeshVertex((0.0, 1.0, 0.0)),
        ],
        [(0, 1, 2)],
        bind_joint=joints[0],
    )
    g.set_root("Skin_pobj", skin_pobj)

    dat = tgg_hsd.DatFile.parse(g.to_bytes())
    cur = dat.root("Chain_pobj").data_offset
    count = 0
    total_tris = 0
    while cur is not None:
        p = dat.parse_pobj(cur)
        assert 1 <= len(p.envelopes(dat)) <= 10
        total_tris += len(dat.decode_pobj_mesh(p).triangles)
        count += 1
        cur = p.next_ptr
    assert count == 2
    assert total_tris == 14

    skin = dat.parse_pobj(dat.root("Skin_pobj").data_offset)
    assert skin.pobj_type == tgg_hsd.PObjType.SKIN
    skin_mesh = dat.decode_pobj_mesh(skin)
    assert skin_mesh.pn_mtx_indices == [3, 3, 3]


def test_build_pobj_stripify_shrinks_display_list():
    verts = [
        tgg_hsd.MeshVertex((float(x), float(y), 0.0), normal=(0.0, 0.0, 1.0), tex0=(x / 4.0, y / 4.0))
        for y in range(5)
        for x in range(5)
    ]
    tris = []
    for y in range(4):
        for x in range(4):
            v00 = y * 5 + x
            tris.append((v00, v00 + 1, v00 + 5))
            tris.append((v00 + 5, v00 + 1, v00 + 6))

    g_strip = tgg_hsd.BlockGraph()
    g_strip.set_root("p", g_strip.build_pobj(verts, tris, stripify=True))
    dat_strip = tgg_hsd.DatFile.parse(g_strip.to_bytes())
    p_strip = dat_strip.parse_pobj(dat_strip.root("p").data_offset)

    g_raw = tgg_hsd.BlockGraph()
    g_raw.set_root("p", g_raw.build_pobj(verts, tris, stripify=False))
    dat_raw = tgg_hsd.DatFile.parse(g_raw.to_bytes())
    p_raw = dat_raw.parse_pobj(dat_raw.root("p").data_offset)

    assert p_strip.n_display < p_raw.n_display
    assert len(dat_strip.decode_pobj_mesh(p_strip).triangles) == len(tris)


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
