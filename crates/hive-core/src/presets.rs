pub struct PresetInfo {
    pub id: &'static str,
    pub name: &'static str,
    pub summary: &'static str,
    pub yaml: &'static str,
}

static PRESETS: &[PresetInfo] = &[
    PresetInfo {
        id: "01_morse_liquids",
        name: "01 · Morse Liquids (2D)",
        summary: "Ligand-monomer 2D Morse liquid mixing with live parameter sliders",
        yaml: include_str!("../../../presets/01_morse_liquids.yml"),
    },
    PresetInfo {
        id: "02_ab_dimers",
        name: "02 · A-B Dimers (2D)",
        summary: "Selective discrete A-B diatomic molecules via steric-shielded Morse bonds",
        yaml: include_str!("../../../presets/02_ab_dimers.yml"),
    },
    PresetInfo {
        id: "03_water_hexagonal_ice",
        name: "03 · Water Hexagonal Ice (3D)",
        summary: "5-site TIP5P 3D water condensing via annealing into tetrahedral Ice Ih",
        yaml: include_str!("../../../presets/03_water_hexagonal_ice.yml"),
    },
    PresetInfo {
        id: "04_rocksalt_striped",
        name: "04 · Colloidal Rocksalt -> Striped (2D)",
        summary: "Pretti et al. (2019) fluid -> square rocksalt -> striped hexagonal transition",
        yaml: include_str!("../../../presets/04_rocksalt_striped.yml"),
    },
    PresetInfo {
        id: "05_tersoff_covalent",
        name: "05 · Tersoff Covalent Network (2D)",
        summary: "Bond-order simplified Tersoff network with tunable coordination parameters",
        yaml: include_str!("../../../presets/05_tersoff_covalent.yml"),
    },
    PresetInfo {
        id: "06_stillinger_weber_3d",
        name: "06 · Stillinger-Weber Tetrahedral (3D)",
        summary: "True 3-body angular Stillinger-Weber 3D tetrahedral network",
        yaml: include_str!("../../../presets/06_stillinger_weber_3d.yml"),
    },
    PresetInfo {
        id: "07_ionic_nacl_crystal",
        name: "07 · Ionic NaCl Crystal (3D)",
        summary: "Charged Na+/Cl- screened Yukawa + WCA cubic ionic crystal self-assembly",
        yaml: include_str!("../../../presets/07_ionic_nacl_crystal.yml"),
    },
    PresetInfo {
        id: "08_gravity_sedimentation",
        name: "08 · Gravity Sedimentation (2D)",
        summary: "Heavy and light Morse species separating under downward gravity",
        yaml: include_str!("../../../presets/08_gravity_sedimentation.yml"),
    },
    PresetInfo {
        id: "09_catalytic_reaction",
        name: "09 · Catalytic Reaction (2D)",
        summary: "Proximity pair reaction A + C -> B + C alongside spontaneous decay",
        yaml: include_str!("../../../presets/09_catalytic_reaction.yml"),
    },
    PresetInfo {
        id: "10_benchmark_100k",
        name: "10 · 100K GPU Benchmark (2D)",
        summary: "100,000-particle argon Morse benchmark for GPU spatial-hash throughput",
        yaml: include_str!("../../../presets/10_benchmark_100k.yml"),
    },
];

pub fn builtin_presets() -> &'static [PresetInfo] {
    PRESETS
}

pub fn find_preset(query: &str) -> Option<&'static PresetInfo> {
    let q = query.trim().to_lowercase();
    PRESETS.iter().find(|p| {
        let id_low = p.id.to_lowercase();
        let short = id_low.split_once('_').map(|x| x.1).unwrap_or(&id_low);
        let num = id_low.split('_').next().unwrap_or("");
        id_low == q || short == q || num == q || id_low.contains(&q)
    })
}
