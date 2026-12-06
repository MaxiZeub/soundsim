//! Données de départ : bibliothèque HP et projet « Sound system dub » de Baptiste.
use soundsim_core::curves::parse_curve;
use soundsim_core::driver::Driver;
use soundsim_core::enclosure::{Enclosure, Flare, HornSegment, Speaker, Wiring};
use soundsim_core::fdtd::Obstacle;
use soundsim_core::filter::{Alignment, Filter};
use soundsim_core::freq::FreqGrid;
use soundsim_core::system::*;

pub fn library() -> Vec<Driver> {
    let d = |id: &str, brand: &str, model: &str, kind: &str, src: &str| Driver { id: id.into(), brand: brand.into(), model: model.into(), kind: kind.into(), source: src.into(), znom: Some(8.0), ..Default::default() };
    vec![
        Driver {
            re: Some(5.5), le: Some(0.4e-3), bl: Some(15.8), fs: Some(61.0), qms: Some(3.1), mms: Some(0.063), sd: Some(0.0551), xmax: Some(5.5e-3), pe: Some(280.0),
            notes: "Médium des caissons 12\" V3. Xmax et Pe : catalogue, non mesurés.".into(),
            ..d("thebox-12-280", "the box", "12-280/8-A", "12\" médium", "mesures HiFi-Selbstbau")
        },
        Driver {
            re: Some(5.7), le: Some(1.2e-3), bl: Some(17.3), fs: Some(52.6), qms: Some(14.08), mms: Some(0.1055), cms: Some(0.09e-3), vas: Some(0.1003), pe: Some(300.0), xmax: Some(4.0e-3),
            notes: "Bas-médium HD15 actuel. Xmax estimé.".into(),
            ..d("thebox-15-300", "the box", "15-300/8-A", "15\" bas-médium", "notice Thomann")
        },
        Driver {
            re: Some(6.5), le: Some(1.4e-3), bl: Some(21.6), fs: Some(35.0), mms: Some(0.102), qms: Some(7.3), sd: Some(0.08563), pe: Some(500.0),
            notes: "Remplaçant prévu du 15-300 (achat prioritaire). Paramètres repris de la simu bas-médium.".into(),
            ..d("eminence-kappa-15lf", "Eminence", "Kappa Pro-15LF-2", "15\" bas-médium", "datasheet")
        },
        Driver {
            re: Some(5.5), le: Some(1.3e-3), bl: Some(23.8), fs: Some(40.0), qms: Some(7.6), qes: Some(0.45), mms: Some(0.185), vas: Some(0.2083), sd: Some(0.1277), xmax: Some(6.0e-3), pe: Some(500.0), sensitivity: Some(96.6),
            notes: "Hog Scoop n°1.".into(),
            ..d("thebox-18-500", "the box", "18-500/8-A", "18\" sub", "datasheet (speakerboxlite)")
        },
        Driver {
            re: Some(5.4), le: Some(2.5e-3), bl: Some(26.5), fs: Some(30.0), qms: Some(7.4), qes: Some(0.31), mms: Some(0.215), vas: Some(0.274), sd: Some(0.122), xmax: Some(12.0e-3), pe: Some(750.0), sensitivity: Some(95.6),
            notes: "Hog Scoop n°2.".into(),
            ..d("rcf-lf18x401", "RCF", "LF18X401", "18\" sub", "datasheet (speakerboxlite)")
        },
    ]
}

const TOP2_FRD: &str = include_str!("top2_v2_estime.frd");

fn lr(hp: Option<f64>, lp: Option<f64>) -> Vec<Filter> {
    let mut v = vec![];
    if let Some(f) = hp {
        v.push(Filter::Highpass { fc: f, order: 4, alignment: Alignment::LinkwitzRiley });
    }
    if let Some(f) = lp {
        v.push(Filter::Lowpass { fc: f, order: 4, alignment: Alignment::LinkwitzRiley });
    }
    v
}

pub fn dub_project() -> Project {
    let hog = |id: &str, name: &str, drv: &str| Cabinet {
        id: id.into(), name: name.into(), driver_id: drv.into(),
        speaker: Speaker {
            // Hog Scoop (S. Ercegović 2006) = tapped horn replié. Géométrie reprise de l'export
            // Hornresp fourni par Baptiste (« Hogscoop / PD 1850/3 ») ; seul le HP diffère.
            // Chambre de gorge Vtc 50,66 L côté arrière HP, S1→S2 entre les deux faces du HP,
            // puis S2→S3→S4→S5 jusqu'à la bouche (longueur totale 2,32 m).
            enclosure: Enclosure::TappedHorn {
                v_throat: 0.05066,
                segments_1: vec![HornSegment { length: 0.8665, s_in: 0.07866, s_out: 0.10524, flare: Flare::Con }],
                segments_2: vec![
                    HornSegment { length: 0.0678, s_in: 0.10524, s_out: 0.13896, flare: Flare::Con },
                    HornSegment { length: 0.0971, s_in: 0.13896, s_out: 0.10674, flare: Flare::Con },
                    HornSegment { length: 1.2861, s_in: 0.10674, s_out: 0.3591, flare: Flare::Exp },
                ],
            },
            n_drivers: 1, wiring: Wiring::Parallel,
        },
        size: [0.636, 0.95, 0.986], stl: None,
        notes: "Hog Scoop (tapped horn), géométrie de l'export Hornresp (Vtc 50,7 L, S1 787 → S5 3591 cm², 2,32 m). Paramètres HP : datasheet, non mesurés.".into(),
        measured: None,
    };
    let x0 = 10.0;
    let src = |id: &str, name: &str, cab: &str, pos: [f64; 3], out: &str, amp: Option<f64>| Source {
        id: id.into(), name: name.into(), cabinet_id: cab.into(), position: pos, azimuth_deg: 0.0, elevation_deg: 0.0,
        volts: 2.83, amp_vmax: amp, output_id: Some(out.into()), filters: vec![], gain_db: 0.0, delay_ms: 0.0, invert: false, enabled: true,
    };
    let out = |id: &str, name: &str, f: Vec<Filter>, color: &str| Output { id: id.into(), name: name.into(), filters: f, gain_db: 0.0, delay_ms: 0.0, invert: false, mute: false, color: color.into(), amp_gain_db: None };
    Project {
        name: "Sound system dub — plein air".into(),
        notes: "Pré-rempli avec le système actuel : 4 sorties de processeur en Linkwitz-Riley 24 dB/oct. Niveaux à 2,83 V par source.".into(),
        drivers: vec![],
        cabinets: vec![
            hog("hog-thomann", "Hog Scoop 18\" (the box 18-500)", "thebox-18-500"),
            hog("hog-rcf", "Hog Scoop 18\" (RCF LF18X401)", "rcf-lf18x401"),
            Cabinet {
                id: "hd15".into(), name: "HD15 bas-médium 578 mm".into(), driver_id: "thebox-15-300".into(),
                // géométrie de l'enregistrement Hornresp « HD15 - PD154 » fourni par Baptiste (HP remplacé)
                speaker: Speaker { enclosure: Enclosure::FrontHorn { v_rear: 0.052, v_front: 0.020, segments: vec![
                    HornSegment { length: 0.2738, s_in: 0.05448, s_out: 0.072216, flare: Flare::Con },
                    HornSegment { length: 0.1525, s_in: 0.072216, s_out: 0.105492, flare: Flare::Con },
                    HornSegment { length: 0.1536, s_in: 0.105492, s_out: 0.178557, flare: Flare::Con },
                    HornSegment { length: 0.0897, s_in: 0.178557, s_out: 0.220616, flare: Flare::Con },
                ] }, n_drivers: 1, wiring: Wiring::Parallel },
                size: [0.578, 0.85, 0.62], stl: None,
                notes: "Géométrie Hornresp HD15 : Vrc 52 L, Vtc 20 L, S1 545 → S5 2206 cm², 67 cm. Paramètres HP : datasheet, non mesurés.".into(), measured: None,
            },
            Cabinet {
                id: "c12v3".into(), name: "Caisson 12\" V3 pavillon".into(), driver_id: "thebox-12-280".into(),
                speaker: Speaker {
                    enclosure: Enclosure::FrontHorn { v_rear: 0.047, v_front: 0.0016, segments: vec![
                        HornSegment { length: 0.23, s_in: 0.04, s_out: 0.3172 * 0.35, flare: Flare::Lin },
                        HornSegment { length: 0.23, s_in: 0.3172 * 0.35, s_out: 0.503 * 0.6, flare: Flare::Lin },
                    ] },
                    n_drivers: 1, wiring: Wiring::Parallel,
                },
                size: [0.578, 0.641, 0.677], stl: None,
                notes: "Caisson 12\" V3 578 × 677 × 641, même modèle que la fiche du 06/12 (105,6 dB / 2,83 V).".into(), measured: None,
            },
            Cabinet {
                id: "top2".into(), name: "Top v2 (PD.CD2 + 5 APT80)".into(), driver_id: String::new(),
                speaker: Speaker { enclosure: Enclosure::InfiniteBaffle, n_drivers: 1, wiring: Wiring::Parallel },
                size: [0.60, 0.40, 0.35], stl: None,
                notes: "Réponse ESTIMÉE depuis les fiches + filtre passif v2 (simu top2 V1), sans filtre actif. Remplacer par une mesure REW.".into(),
                measured: parse_curve(TOP2_FRD).ok(),
            },
        ],
        outputs: vec![
            out("sub", "Sub", lr(Some(35.0), Some(90.0)), "#ff8a3d"),
            out("lowmid", "Bas-médium", lr(Some(90.0), Some(180.0)), "#d2a8ff"),
            out("mid", "Médium", lr(Some(180.0), Some(1200.0)), "#ff6b81"),
            out("high", "Aigu", lr(Some(1200.0), None), "#7ee787"),
        ],
        sources: vec![
            src("s1", "Sub Hog Thomann", "hog-thomann", [x0 - 0.33, 2.0, 0.49], "sub", None),
            src("s2", "Sub Hog RCF", "hog-rcf", [x0 + 0.33, 2.0, 0.49], "sub", None),
            src("s3", "HD15 gauche", "hd15", [x0 - 0.3, 2.0, 1.30], "lowmid", None),
            src("s4", "HD15 droite", "hd15", [x0 + 0.3, 2.0, 1.30], "lowmid", None),
            src("s5", "12\" V3 gauche", "c12v3", [x0 - 0.3, 2.0, 1.95], "mid", Some(40.0)),
            src("s6", "12\" V3 droite", "c12v3", [x0 + 0.3, 2.0, 1.95], "mid", Some(40.0)),
            src("s7", "Top v2", "top2", [x0, 2.0, 2.47], "high", None),
        ],
        environment: Environment::Outdoor { size: [20.0, 30.0, 8.0], ground_absorption: 0.1, temp_c: 20.0, rh: 60.0 },
        listeners: vec![
            Listener { name: "Devant (5 m)".into(), position: [x0, 7.0, 1.6] },
            Listener { name: "Milieu (12 m)".into(), position: [x0, 14.0, 1.6] },
            Listener { name: "Fond (25 m)".into(), position: [x0, 27.0, 1.6] },
            Listener { name: "Côté (12 m, 6 m à droite)".into(), position: [x0 + 6.0, 14.0, 1.6] },
        ],
        map_height: 1.6,
        map_step: 0.25,
        freq: FreqGrid::new(20.0, 20000.0, 24),
        fdtd: FdtdOptions { enabled: true, fmax: 250.0, ppw: 10.0, duration: 0.25, cabinets_as_obstacles: true, snapshots: 80 },
        obstacles: Vec::<Obstacle>::new(),
        // public debout devant le système (1,5 pers./m²)
        audience: vec![Crowd { name: "Public".into(), zone: Some([4.0, 5.0, 16.0, 22.0]), density: 1.5, positions: vec![], height: 1.75, absorption: 0.5 }],
        scenarios: vec![],
    }
}

pub fn room_project() -> Project {
    let mut p = dub_project();
    p.name = "Sound system dub — salle 20 × 12 × 5 m".into();
    p.environment = Environment::Room { size: [20.0, 12.0, 5.0], absorption: [Some(0.1), Some(0.1), Some(0.15), Some(0.3), Some(0.05), Some(0.2)], temp_c: 22.0, rh: 50.0, ism_order: 3 };
    for s in p.sources.iter_mut() {
        s.position[1] = 1.0;
    }
    p.audience = vec![Crowd { name: "Public".into(), zone: Some([2.0, 3.5, 18.0, 11.0]), density: 2.0, positions: vec![], height: 1.75, absorption: 0.5 }];
    p.listeners = vec![
        Listener { name: "Devant (4 m)".into(), position: [10.0, 5.0, 1.6] },
        Listener { name: "Centre".into(), position: [10.0, 7.0, 1.6] },
        Listener { name: "Fond".into(), position: [10.0, 11.0, 1.6] },
        Listener { name: "Coin".into(), position: [2.0, 10.5, 1.6] },
    ];
    p.fdtd.duration = 1.2;
    p.fdtd.fmax = 300.0;
    p
}
