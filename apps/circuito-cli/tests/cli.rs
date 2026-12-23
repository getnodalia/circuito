// SPDX-License-Identifier: MIT OR Apache-2.0
//! The real `circuito` binary, run on the shipped examples and on hostile input.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};

fn example(name: &str) -> String {
    format!("{}/../../examples/{name}", env!("CARGO_MANIFEST_DIR"))
}

fn scratch(name: &str) -> PathBuf {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("circuito-cli-tests");
    std::fs::create_dir_all(&dir).unwrap();
    dir.join(name)
}

fn run_stdin(args: &[&str], stdin: &[u8]) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_circuito"))
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // The child may exit before reading everything; a broken pipe here is fine.
    let _ = child.stdin.take().unwrap().write_all(stdin);
    child.wait_with_output().unwrap()
}

fn run(args: &[&str]) -> Output {
    run_stdin(args, b"")
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

fn errtext(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn code(o: &Output) -> i32 {
    o.status.code().unwrap()
}

/// Parse the CSV sections that `sim --csv` prints: (comment line, header, rows).
fn csv_sections(text: &str) -> Vec<(String, Vec<String>, Vec<Vec<f64>>)> {
    let mut sections = Vec::new();
    let mut lines = text.lines().peekable();
    while let Some(line) = lines.next() {
        if line.is_empty() {
            continue;
        }
        assert!(line.starts_with('#'), "expected a comment, got {line}");
        let comment = line.to_string();
        while lines.peek().is_some_and(|l| l.starts_with("# warning")) {
            lines.next();
        }
        let header: Vec<String> = lines.next().unwrap().split(',').map(String::from).collect();
        let mut rows = Vec::new();
        while let Some(l) = lines.peek() {
            if l.is_empty() || l.starts_with('#') {
                break;
            }
            let row: Vec<f64> = lines
                .next()
                .unwrap()
                .split(',')
                .map(|c| c.parse().unwrap())
                .collect();
            assert_eq!(row.len(), header.len());
            rows.push(row);
        }
        sections.push((comment, header, rows));
    }
    sections
}

fn col(header: &[String], name: &str) -> usize {
    header.iter().position(|h| h == name).unwrap()
}

fn rel(a: f64, b: f64) -> f64 {
    (a - b).abs() / b.abs().max(1e-300)
}

// ---- sim: values against closed forms ---------------------------------------------------------

#[test]
fn schematic_divider_op_matches_the_closed_form() {
    let o = run(&["sim", &example("divider.circuito"), "--csv"]);
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    let s = csv_sections(&out(&o));
    assert_eq!(s.len(), 1);
    let (_, h, rows) = &s[0];
    // 10 V over 1k + 2.2k: V(OUT) = 10 * 2.2/3.2 = 6.875 V, I = 10/3.2k = 3.125 mA.
    assert!(rel(rows[0][col(h, "V(OUT)")], 6.875) < 1e-9);
    assert!(rel(rows[0][col(h, "I(R1)")], 3.125e-3) < 1e-9);
    assert!(rel(rows[0][col(h, "I(V1)")], -3.125e-3) < 1e-9);
}

#[test]
fn rc_lowpass_ac_follows_the_transfer_function_at_every_row() {
    let o = run(&["sim", &example("rc-lowpass.cir"), "--csv", "-a", "1"]);
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    let s = csv_sections(&out(&o));
    let (comment, h, rows) = &s[0];
    assert!(comment.contains(".ac"), "{comment}");
    let (f, m, p) = (
        col(h, "frequency"),
        col(h, "mag(V(out))"),
        col(h, "phase_deg(V(out))"),
    );
    assert_eq!(
        rows.len(),
        41,
        "10 points per decade over 4 decades, both ends"
    );
    for r in rows {
        let w_rc = 2.0 * std::f64::consts::PI * r[f] * 1e3 * 100e-9;
        let mag = 1.0 / (1.0 + w_rc * w_rc).sqrt();
        let phase = -w_rc.atan().to_degrees();
        assert!(rel(r[m], mag) < 1e-6, "f={} mag {} vs {}", r[f], r[m], mag);
        assert!((r[p] - phase).abs() < 1e-4, "f={} phase", r[f]);
    }
}

#[test]
fn rc_step_response_in_json_ends_at_the_analytic_value() {
    let o = run(&["sim", &example("rc-lowpass.cir"), "--json", "-a", "2"]);
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    let doc: serde_json::Value = serde_json::from_str(&out(&o)).unwrap();
    let r = &doc["results"][0];
    assert!(r["analysis"].as_str().unwrap().starts_with(".tran"));
    let t: Vec<f64> = r["axis"]["values"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_f64().unwrap())
        .collect();
    let sig = r["signals"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "V(out)")
        .unwrap();
    let v: Vec<f64> = sig["values"]
        .as_array()
        .unwrap()
        .iter()
        .map(|x| x.as_f64().unwrap())
        .collect();
    assert_eq!(t.len(), v.len());
    assert!((t[t.len() - 1] - 1e-3).abs() < 1e-12, "ends at tstop");
    // The pulse rises in 1 ns; tau = RC = 100 us. Default tolerances: see the simulator README; the
    // error stays under 2e-3 of the 1 V step.
    for (t, v) in t.iter().zip(&v) {
        let exact = 1.0 - (-(t - 0.5e-9).max(0.0) / 1e-4).exp();
        assert!((v - exact).abs() < 2e-3, "t={t} v={v} exact={exact}");
    }
    assert_eq!(r["info"]["dc_method"], "newton");
}

#[test]
fn series_rlc_resonance_peaks_at_f0_with_the_right_q() {
    let o = run(&["sim", &example("series-rlc.cir"), "--csv", "-a", "1"]);
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    let (_, h, rows) = &csv_sections(&out(&o))[0];
    let (f, m) = (col(h, "frequency"), col(h, "mag(V(b))"));
    let (l, c, r) = (10e-3, 100e-9, 10.0);
    let mut best = (0.0, 0.0);
    for row in rows {
        let w = 2.0 * std::f64::consts::PI * row[f];
        // |Vb/Vin| = 1 / |1 - w^2 L C + j w R C|
        let re = 1.0 - w * w * l * c;
        let im = w * r * c;
        assert!(rel(row[m], 1.0 / re.hypot(im)) < 1e-6, "f={}", row[f]);
        if row[m] > best.1 {
            best = (row[f], row[m]);
        }
    }
    let f0 = 1.0 / (2.0 * std::f64::consts::PI * (l * c).sqrt());
    let q = (l / c).sqrt() / r;
    assert!(rel(best.0, f0) < 0.06, "grid peak {} vs f0 {f0}", best.0);
    // The grid has 40 points per decade, so the sampled peak is within a few percent of Q
    // only when a point lands near f0; require it to be at least half of Q and never above it.
    assert!(
        best.1 > q / 2.0 && best.1 < q * 1.001,
        "peak {} vs Q {q}",
        best.1
    );
}

#[test]
fn opamp_inverting_amplifier_matches_the_finite_gain_solution() {
    let o = run(&["sim", &example("opamp-amplifier.cir"), "--csv", "-a", "1"]);
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    let (_, h, rows) = &csv_sections(&out(&o))[0];
    // Solve the circuit exactly: Vo = k*vi with k = (-A + Rout/R2)/(1 + Rout/R2), and KCL at the
    // inverting node (Vin - vi)/R1 = (vi - Vo)/R2.
    let (a, rout, r1, r2, vin) = (1e5, 75.0, 1e3, 1e4, 0.1);
    let k = (-a + rout / r2) / (1.0 + rout / r2);
    let vi = vin / (1.0 + r1 * (1.0 - k) / r2);
    let vo = k * vi;
    assert!(rel(rows[0][col(h, "V(out)")], vo) < 1e-6);
    assert!(rel(rows[0][col(h, "V(inv)")], vi) < 1e-4);
    assert!((vo + 1.0).abs() < 1e-3, "gain is -R2/R1 to 0.1%");
}

#[test]
fn opamp_dc_sweep_is_linear_inside_the_rails_and_saturates_outside() {
    let o = run(&["sim", &example("opamp-amplifier.cir"), "--csv", "-a", "2"]);
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    let (_, h, rows) = &csv_sections(&out(&o))[0];
    let (s, vo) = (col(h, "V1"), col(h, "V(out)"));
    assert_eq!(rows.len(), 13);
    for r in rows {
        if r[s].abs() <= 1.0 {
            assert!(
                (r[vo] + 10.0 * r[s]).abs() < 0.01 * r[s].abs() + 1e-3,
                "{r:?}"
            );
        }
        assert!(
            r[vo].abs() <= 12.0 + 1e-6,
            "output stays within the +-12 V rails: {r:?}"
        );
    }
    let first = rows.first().unwrap();
    let last = rows.last().unwrap();
    assert!(
        first[vo] > 11.0 && last[vo] < -11.0,
        "saturates at both ends"
    );
}

#[test]
fn diode_rectifier_peaks_one_diode_drop_below_the_source_and_holds_the_charge() {
    let o = run(&["sim", &example("diode-rectifier.cir"), "--csv"]);
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    let (_, h, rows) = &csv_sections(&out(&o))[0];
    let (t, v) = (col(h, "time"), col(h, "V(out)"));
    let peak = rows.iter().map(|r| r[v]).fold(f64::MIN, f64::max);
    // A 5 V peak minus a silicon diode drop of 0.6 to 0.8 V at these currents.
    assert!(peak > 4.1 && peak < 4.5, "peak {peak}");
    // After the first cycle the 10 uF capacitor never discharges below the ripple floor:
    // 1k load, tau = 10 ms, so droop over one 1 ms period is under 10 % of the peak.
    let floor = rows
        .iter()
        .filter(|r| r[t] > 1.5e-3)
        .map(|r| r[v])
        .fold(f64::MAX, f64::min);
    assert!(floor > 0.8 * peak, "floor {floor} peak {peak}");
}

// ---- circuits written as code -----------------------------------------------------------------

#[test]
fn a_circuit_written_as_code_simulates_like_the_drawn_one() {
    let o = run(&["sim", &example("divider.circ"), "--csv"]);
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    let (_, h, rows) = &csv_sections(&out(&o))[0];
    assert!(rel(rows[0][col(h, "V(out)")], 6.875) < 1e-9);
    assert!(rel(rows[0][col(h, "I(R1)")], 3.125e-3) < 1e-9);
}

#[test]
fn code_is_checked_and_turned_into_a_netlist() {
    let o = run(&["erc", &example("common-emitter.circ")]);
    assert_eq!(code(&o), 0, "{}", out(&o));
    let n = run(&["netlist", &example("divider.circ")]);
    assert_eq!(code(&n), 0, "{}", errtext(&n));
    assert!(out(&n).contains("R1"), "{}", out(&n));
}

#[test]
fn a_mistake_in_code_names_the_line() {
    let o = run_stdin(&["erc", "-"], b"R1 1k a\n");
    // Standard input is read as a schematic in JSON, so code there is refused with a reason.
    assert_ne!(code(&o), 0);
    let bad = scratch("bad.circ");
    std::fs::write(&bad, "V1 5 in gnd\nR1 1k in out extra\nop\n").unwrap();
    let o = run(&["sim", &bad.to_string_lossy()]);
    assert_eq!(code(&o), 1, "{}", errtext(&o));
    assert!(errtext(&o).contains("line 2"), "{}", errtext(&o));
}

// ---- erc and netlist --------------------------------------------------------------------------

#[test]
fn erc_passes_a_clean_schematic_and_reports_json() {
    let o = run(&["erc", &example("divider.circuito")]);
    assert_eq!(code(&o), 0, "{}", out(&o));
    assert!(out(&o).contains("0 error(s)"), "{}", out(&o));
    let j = run(&["erc", &example("divider.circuito"), "--json"]);
    assert_eq!(code(&j), 0);
    let doc: serde_json::Value = serde_json::from_str(&out(&j)).unwrap();
    assert!(doc["violations"].as_array().unwrap().is_empty());
}

#[test]
fn erc_fails_with_exit_1_and_names_the_unconnected_pins() {
    let mut b = circuito_core::schematic::builder::Builder::new("loose");
    b.place("R", "R1", "1k", 0, 0);
    let path = scratch("loose.circuito");
    std::fs::write(&path, b.build().to_json().unwrap()).unwrap();
    let o = run(&["erc", path.to_str().unwrap()]);
    assert_eq!(code(&o), 1);
    let text = out(&o);
    assert!(text.contains("E001") && text.contains("R1"), "{text}");
}

#[test]
fn netlist_round_trips_through_the_spice_reader_and_simulates_the_same() {
    let o = run(&["netlist", &example("divider.circuito")]);
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    let text = out(&o);
    assert!(
        text.contains("R1 IN OUT 1k") && text.contains("R2 OUT 0 2.2k"),
        "{text}"
    );
    let o2 = run_stdin(&["sim", "-", "--csv"], text.as_bytes());
    assert_eq!(code(&o2), 0, "{}", errtext(&o2));
    let (_, h, rows) = &csv_sections(&out(&o2))[0];
    assert!(rel(rows[0][col(h, "V(OUT)")], 6.875) < 1e-9);
}

#[test]
fn output_file_is_written_atomically_and_leaves_no_temporary() {
    let path = scratch("divider.cir");
    let _ = std::fs::remove_file(&path);
    let o = run(&[
        "netlist",
        &example("divider.circuito"),
        "-o",
        path.to_str().unwrap(),
    ]);
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    assert!(out(&o).is_empty());
    assert!(std::fs::read_to_string(&path)
        .unwrap()
        .contains("R1 IN OUT 1k"));
    assert!(!scratch("divider.cir.tmp-circuito").exists());
}

// ---- failures say what is wrong ---------------------------------------------------------------

#[test]
fn bad_command_lines_exit_2() {
    for args in [
        &["frobnicate"][..],
        &["sim"],
        &["sim", "a", "--format", "xml"],
    ] {
        let o = run(args);
        assert_eq!(code(&o), 2, "{args:?}");
        assert!(errtext(&o).starts_with("circuito: "), "{args:?}");
    }
    assert_eq!(code(&run(&[])), 0, "no arguments prints the help");
    assert!(out(&run(&["--help"])).contains("USAGE"));
    assert!(out(&run(&["--version"])).starts_with("circuito 0."));
}

#[test]
fn missing_file_and_unreadable_input_exit_1_with_the_path() {
    let o = run(&["sim", "/no/such/file.cir"]);
    assert_eq!(code(&o), 1);
    assert!(errtext(&o).contains("/no/such/file.cir"), "{}", errtext(&o));
    let o = run_stdin(&["sim", "-"], &[0xff, 0xfe, 0x00, 0x80]);
    assert_eq!(code(&o), 1);
    assert!(errtext(&o).contains("UTF-8"), "{}", errtext(&o));
}

#[test]
fn syntax_errors_carry_the_line_number() {
    let o = run_stdin(&["sim", "-"], b"title\nR1 a 0 1k\nQ1 a b\n.op\n");
    assert_eq!(code(&o), 1);
    assert!(errtext(&o).contains("line 3"), "{}", errtext(&o));
}

#[test]
fn a_file_without_analysis_cards_says_so() {
    let o = run_stdin(&["sim", "-"], b"t\nV1 a 0 1\nR1 a 0 1k\n");
    assert_eq!(code(&o), 1);
    assert!(errtext(&o).contains("no analysis card"), "{}", errtext(&o));
}

#[test]
fn analysis_index_out_of_range_is_reported() {
    let o = run(&["sim", &example("divider.circuito"), "-a", "3"]);
    assert_eq!(code(&o), 1);
    assert!(errtext(&o).contains("1 analysis card"), "{}", errtext(&o));
}

#[test]
fn a_voltage_source_loop_names_the_elements() {
    let o = run_stdin(&["sim", "-"], b"loop\nV1 a 0 1\nV2 a 0 2\nR1 a 0 1k\n.op\n");
    assert_eq!(code(&o), 1);
    let e = errtext(&o);
    assert!(
        e.contains("V1") && e.contains("V2") && e.contains("loop"),
        "{e}"
    );
}

#[test]
fn one_failing_analysis_does_not_hide_the_others() {
    // The .ac has no source with an AC value, so it fails; the .op still runs and is printed.
    let o = run_stdin(
        &["sim", "-"],
        b"t\nV1 a 0 5\nR1 a 0 1k\n.ac dec 5 1 100\n.op\n",
    );
    assert_eq!(code(&o), 1, "partial failure is still a failure");
    assert!(errtext(&o).contains(".ac"), "{}", errtext(&o));
    assert!(out(&o).contains("V(a)"), "{}", out(&o));
}

#[test]
fn an_absurd_transient_is_refused_not_attempted() {
    let o = run_stdin(
        &["sim", "-"],
        b"t\nV1 a 0 SIN(0 1 1e9)\nR1 a 0 1k\n.tran 1p 1e6\n",
    );
    assert_eq!(code(&o), 1);
    assert!(!errtext(&o).is_empty());
}

#[test]
fn hostile_inputs_never_crash() {
    let samples: Vec<Vec<u8>> = vec![
        vec![],
        b"{".to_vec(),
        b"{\"format_version\": 1}".to_vec(),
        b"{\"format_version\": 999, \"sheets\": []}".to_vec(),
        b"[1,2,3]".to_vec(),
        b".tran\n.ac\n.dc\n".to_vec(),
        b"t\nR1 a 0 1e999\n.op\n".to_vec(),
        b"t\nC1 a 0 -1\nV1 a 0 1\n.op\n".to_vec(),
        (0..=255u8).collect(),
        "t\n".repeat(1000).into_bytes(),
    ];
    for s in &samples {
        for cmd in ["sim", "erc", "netlist", "drc"] {
            let o = run_stdin(&[cmd, "-"], s);
            let c = code(&o);
            assert!(
                c == 0 || c == 1,
                "{cmd} on {:?} exited {c}",
                String::from_utf8_lossy(s)
            );
        }
    }
}

// ---- drc and gerber -------------------------------------------------------------------------

fn sample_board_path() -> String {
    example("sample-board.circuito-pcb")
}

/// The sample board with a VCC track laid 0.02 mm from the SIG track.
fn board_with_planted_violation(name: &str) -> String {
    use circuito_pcb::board::{Board, NetId, Track, TrackGeom};
    use circuito_pcb::geom::Point;
    use circuito_pcb::layer::Layer;
    let mut board =
        Board::from_json(&std::fs::read_to_string(sample_board_path()).unwrap()).unwrap();
    let id = board.next_id();
    board.tracks.push(Track {
        id,
        net: Some(NetId(1)),
        layer: Layer::FCu,
        width: 250_000,
        geom: TrackGeom::Segment {
            start: Point::new(16_000_000, 9_000_000),
            end: Point::new(20_000_000, 9_000_000),
        },
    });
    let path = scratch(name);
    std::fs::write(&path, board.to_json().unwrap()).unwrap();
    path.to_string_lossy().into_owned()
}

#[test]
fn drc_passes_the_sample_board() {
    let o = run(&["drc", &sample_board_path()]);
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    assert!(out(&o).contains("0 error(s), 0 warning(s) against generic-2layer-6-6"));
}

#[test]
fn drc_json_of_a_clean_board_is_well_formed() {
    let o = run(&[
        "drc",
        &sample_board_path(),
        "--json",
        "--profile",
        "generic-2layer",
    ]);
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    let v: serde_json::Value = serde_json::from_str(&out(&o)).unwrap();
    assert_eq!(v["profile"], "generic-2layer-6-6");
    assert_eq!(v["errors"], 0);
    assert!(v["violations"].as_array().unwrap().is_empty());
}

#[test]
fn drc_finds_a_planted_clearance_violation() {
    let file = board_with_planted_violation("planted.circuito-pcb");
    let o = run(&["drc", &file]);
    assert_eq!(code(&o), 1, "{}", errtext(&o));
    let text = out(&o);
    assert!(text.contains("error[clearance.track_track] F.Cu"), "{text}");
    assert!(text.contains("against generic-2layer-6-6"), "{text}");

    let o = run(&["drc", &file, "--json"]);
    assert_eq!(code(&o), 1);
    let v: serde_json::Value = serde_json::from_str(&out(&o)).unwrap();
    assert!(v["errors"].as_u64().unwrap() >= 1);
    assert!(v["violations"]
        .as_array()
        .unwrap()
        .iter()
        .any(|x| x["code"] == "clearance.track_track" && x["severity"] == "error"));
}

#[test]
fn drc_reports_a_board_the_profile_cannot_make() {
    // A four-layer board against the two-layer profile.
    use circuito_pcb::board::Board;
    let mut board = Board::new("four", 4).unwrap();
    board.outline = Some(circuito_pcb::board::Outline::rectangle(
        0, 0, 10_000_000, 10_000_000,
    ));
    let path = scratch("four.circuito-pcb");
    std::fs::write(&path, board.to_json().unwrap()).unwrap();
    let file = path.to_string_lossy().into_owned();
    let o = run(&["drc", &file, "--profile", "generic-2layer"]);
    assert_eq!(code(&o), 1);
    assert!(out(&o).contains("profile.layers"), "{}", out(&o));
    // The default picks the four-layer profile for it.
    let o = run(&["drc", &file]);
    assert_eq!(code(&o), 0, "{}", out(&o));
    assert!(out(&o).contains("generic-4layer-5-5"));
}

#[test]
fn drc_rejects_bad_input_with_a_message() {
    let o = run(&["drc", &sample_board_path(), "--profile", "nope"]);
    assert_eq!(code(&o), 1);
    assert!(
        errtext(&o).contains("unknown profile `nope`"),
        "{}",
        errtext(&o)
    );
    assert!(errtext(&o).contains("generic-2layer-6-6"));

    let o = run(&["drc", "/nonexistent/board.circuito-pcb"]);
    assert_eq!(code(&o), 1);
    assert!(errtext(&o).contains("cannot open"));

    let o = run_stdin(&["drc", "-"], b"{ not a board");
    assert_eq!(code(&o), 1);
    assert!(!errtext(&o).is_empty());

    let o = run(&["drc"]);
    assert_eq!(code(&o), 2);
}

#[test]
fn drc_reads_a_board_from_standard_input() {
    let text = std::fs::read(sample_board_path()).unwrap();
    let o = run_stdin(&["drc", "-"], &text);
    assert_eq!(code(&o), 0, "{}", errtext(&o));
}

#[test]
fn gerber_writes_every_manufacturing_file() {
    let dir = scratch("gerber-out");
    let _ = std::fs::remove_dir_all(&dir);
    let o = run(&[
        "gerber",
        &sample_board_path(),
        "--out",
        &dir.to_string_lossy(),
    ]);
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    for want in [
        "rc-lowpass-F_Cu.gbr",
        "rc-lowpass-B_Cu.gbr",
        "rc-lowpass-F_Mask.gbr",
        "rc-lowpass-Edge_Cuts.gbr",
        "rc-lowpass-PTH.drl",
        "rc-lowpass-pos.csv",
        "rc-lowpass-bom.csv",
    ] {
        assert!(
            names.iter().any(|n| n == want),
            "{want} missing in {names:?}"
        );
    }
    assert!(
        !names.iter().any(|n| n.contains("tmp-circuito")),
        "a temporary file was left: {names:?}"
    );
    assert!(out(&o).contains(&format!("{} file(s) written", names.len())));

    // The files say what the board says: our own reader accepts them.
    let copper = std::fs::read_to_string(dir.join("rc-lowpass-F_Cu.gbr")).unwrap();
    assert!(
        copper.starts_with("%TF.") || copper.contains("%FSLAX46Y46*%"),
        "{copper:.200}"
    );
    assert!(copper.contains("M02*"));
    let image = circuito_pcb::gerber::read_gerber(&copper).unwrap();
    assert!(!image.objects.is_empty());
    let drill = std::fs::read_to_string(dir.join("rc-lowpass-PTH.drl")).unwrap();
    assert!(circuito_pcb::excellon::read_excellon(&drill).is_ok());
    let bom = std::fs::read_to_string(dir.join("rc-lowpass-bom.csv")).unwrap();
    assert!(
        bom.contains("R1") && bom.contains("C1") && bom.contains("J1"),
        "{bom}"
    );
    let pos = std::fs::read_to_string(dir.join("rc-lowpass-pos.csv")).unwrap();
    assert!(pos.starts_with("Ref,Value,Package,PosX,PosY,Rot,Side"));
    assert!(
        pos.contains("R1,10k,R_0603,14.000000,8.730000,0.000,top"),
        "{pos}"
    );
}

#[test]
fn gerber_is_reproducible() {
    let (a, b) = (scratch("gerber-a"), scratch("gerber-b"));
    for d in [&a, &b] {
        let _ = std::fs::remove_dir_all(d);
        let o = run(&[
            "gerber",
            &sample_board_path(),
            "--out",
            &d.to_string_lossy(),
        ]);
        assert_eq!(code(&o), 0);
    }
    for entry in std::fs::read_dir(&a).unwrap() {
        let name = entry.unwrap().file_name();
        assert_eq!(
            std::fs::read(a.join(&name)).unwrap(),
            std::fs::read(b.join(&name)).unwrap(),
            "{name:?} differs between runs"
        );
    }
}

#[test]
fn gerber_rejects_bad_input_and_writes_nothing() {
    let dir = scratch("gerber-bad");
    let _ = std::fs::remove_dir_all(&dir);
    let o = run_stdin(&["gerber", "-", "--out", &dir.to_string_lossy()], b"{}");
    assert_eq!(code(&o), 1);
    assert!(!errtext(&o).is_empty());
    assert!(
        !dir.exists(),
        "no directory should be created for a bad board"
    );

    let o = run(&["gerber", &sample_board_path()]);
    assert_eq!(code(&o), 2);
    assert!(errtext(&o).contains("--out"));
}

const KICAD_BOARD: &str = r#"(kicad_pcb (version 20240108) (generator "pcbnew")
  (layers (0 "F.Cu" signal) (31 "B.Cu" signal) (44 "Edge.Cuts" user))
  (net 0 "") (net 1 "GND")
  (footprint "Lib:R_0603" (layer "F.Cu") (at 10 10)
    (property "Reference" "R1") (property "Value" "10k")
    (pad "1" smd rect (at -0.8 0) (size 0.8 0.9) (layers "F.Cu" "F.Paste" "F.Mask") (net 1 "GND"))
    (pad "2" smd rect (at 0.8 0) (size 0.8 0.9) (layers "F.Cu" "F.Paste" "F.Mask")))
  (segment (start 9.2 10) (end 5 10) (width 0.25) (layer "F.Cu") (net 1))
  (gr_rect (start 0 0) (end 20 20) (stroke (width 0.1) (type default)) (fill none) (layer "Edge.Cuts"))
  (dimension (type aligned)))
"#;

#[test]
fn a_kicad_board_is_converted_and_the_engine_runs_on_it() {
    let dir = scratch("kicad");
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("demo.kicad_pcb");
    let dst = dir.join("demo.circuito-pcb");
    std::fs::write(&src, KICAD_BOARD).unwrap();
    let o = run(&[
        "import-kicad",
        src.to_str().unwrap(),
        "--out",
        dst.to_str().unwrap(),
    ]);
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    assert!(
        out(&o).contains("1 footprint(s), 1 track(s)"),
        "{}",
        out(&o)
    );
    assert!(
        errtext(&o).contains("dimension"),
        "unimported items are reported: {}",
        errtext(&o)
    );
    let o = run(&[
        "gerber",
        dst.to_str().unwrap(),
        "--out",
        dir.join("fab").to_str().unwrap(),
    ]);
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    assert!(dir.join("fab").read_dir().unwrap().count() >= 5);
    let o = run(&["drc", dst.to_str().unwrap()]);
    assert!(matches!(code(&o), 0 | 1), "{}", errtext(&o));
}

#[test]
fn import_kicad_refuses_other_files_and_missing_arguments() {
    let dir = scratch("kicad-bad");
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("x.kicad_pcb");
    std::fs::write(&src, "(kicad_symbol_lib (version 1))").unwrap();
    let o = run(&[
        "import-kicad",
        src.to_str().unwrap(),
        "--out",
        dir.join("y.circuito-pcb").to_str().unwrap(),
    ]);
    assert_eq!(code(&o), 1);
    assert!(errtext(&o).contains("not a KiCad board"), "{}", errtext(&o));
    assert_eq!(code(&run(&["import-kicad", src.to_str().unwrap()])), 2);
}

/// A KiCad divider whose supply comes from a sub-sheet: R1 and R2 are in the root file, the
/// `+5V` port is in `supply.kicad_sch`, joined to the root through the sheet pin `V`.
const KICAD_SCHEMATIC: &str = r##"(kicad_sch (version 20231120) (generator "eeschema")
  (title_block (title "Divider"))
  (lib_symbols
    (symbol "Device:R" (property "Reference" "R" (at 0 0 0)) (property "Value" "R" (at 0 0 0))
      (symbol "R_1_1"
        (pin passive line (at 0 3.81 270) (length 1.27) (name "~") (number "1"))
        (pin passive line (at 0 -3.81 90) (length 1.27) (name "~") (number "2"))))
    (symbol "power:GND" (power) (property "Reference" "#PWR" (at 0 0 0)) (property "Value" "GND" (at 0 0 0))
      (symbol "GND_1_1" (pin power_in line (at 0 0 270) (length 0) hide (name "GND") (number "1")))))
  (symbol (lib_id "Device:R") (at 101.6 101.6 0) (unit 1) (uuid "a")
    (property "Reference" "R1" (at 0 0 0)) (property "Value" "10k" (at 0 0 0)))
  (symbol (lib_id "Device:R") (at 101.6 114.3 0) (unit 1) (uuid "b")
    (property "Reference" "R2" (at 0 0 0)) (property "Value" "4k7" (at 0 0 0)))
  (symbol (lib_id "power:GND") (at 101.6 118.11 0) (unit 1) (uuid "c")
    (property "Reference" "#PWR02" (at 0 0 0)) (property "Value" "GND" (at 0 0 0)))
  (wire (pts (xy 101.6 105.41) (xy 101.6 110.49)) (uuid "w"))
  (label "mid" (at 101.6 105.41 0) (uuid "l"))
  (sheet (at 88.9 80.01) (size 25.4 12.7) (uuid "s")
    (property "Sheetname" "Supply" (at 0 0 0)) (property "Sheetfile" "supply.kicad_sch" (at 0 0 0))
    (pin "V" output (at 101.6 97.79 270) (uuid "p"))))
"##;

const KICAD_SUPPLY: &str = r##"(kicad_sch (version 20231120) (generator "eeschema")
  (lib_symbols
    (symbol "power:+5V" (power) (property "Reference" "#PWR" (at 0 0 0)) (property "Value" "+5V" (at 0 0 0))
      (symbol "+5V_1_1" (pin power_in line (at 0 0 90) (length 0) hide (name "+5V") (number "1")))))
  (symbol (lib_id "power:+5V") (at 25.4 25.4 0) (unit 1) (uuid "d")
    (property "Reference" "#PWR01" (at 0 0 0)) (property "Value" "+5V" (at 0 0 0)))
  (hierarchical_label "V" (shape output) (at 25.4 25.4 0) (uuid "h")))
"##;

#[test]
fn a_kicad_schematic_with_a_sub_sheet_is_converted_and_the_engine_runs_on_it() {
    let dir = scratch("kicad-sch");
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("divider.kicad_sch");
    let dst = dir.join("divider.circuito");
    std::fs::write(&src, KICAD_SCHEMATIC).unwrap();
    std::fs::write(dir.join("supply.kicad_sch"), KICAD_SUPPLY).unwrap();
    let o = run(&[
        "import-kicad",
        src.to_str().unwrap(),
        "--out",
        dst.to_str().unwrap(),
    ]);
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    assert!(out(&o).contains("2 sheet(s), 2 part(s)"), "{}", out(&o));
    // The +5V port on the sub-sheet reaches R1 through the sheet pin and the hierarchical label.
    let o = run(&["netlist", dst.to_str().unwrap()]);
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    let net = out(&o);
    // A net that crosses a sheet boundary is named after the sheet pin (a label wins over a port).
    assert!(net.lines().any(|l| l == "R1 Supply/V mid 10k"), "{net}");
    assert!(net.lines().any(|l| l == "R2 mid 0 4.7k"), "{net}");
    let o = run(&["erc", dst.to_str().unwrap()]);
    assert_eq!(code(&o), 0, "{}{}", out(&o), errtext(&o));
}

#[test]
fn a_kicad_schematic_from_stdin_reports_sub_sheets_it_cannot_read() {
    let dir = scratch("kicad-sch-stdin");
    std::fs::create_dir_all(&dir).unwrap();
    let dst = dir.join("divider.circuito");
    let o = run_stdin(
        &["import-kicad", "-", "--out", dst.to_str().unwrap()],
        KICAD_SCHEMATIC.as_bytes(),
    );
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    assert!(errtext(&o).contains("standard input"), "{}", errtext(&o));
    assert!(dst.exists());
}

#[test]
fn a_board_is_written_as_kicad_and_read_back() {
    let dir = scratch("kicad-export");
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("demo.kicad_pcb");
    let board = dir.join("demo.circuito-pcb");
    let back = dir.join("again.kicad_pcb");
    let second = dir.join("again.circuito-pcb");
    std::fs::write(&src, KICAD_BOARD).unwrap();
    let o = run(&[
        "import-kicad",
        src.to_str().unwrap(),
        "--out",
        board.to_str().unwrap(),
    ]);
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    let o = run(&[
        "export-kicad",
        board.to_str().unwrap(),
        "--out",
        back.to_str().unwrap(),
    ]);
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    assert!(
        out(&o).contains("1 footprint(s), 1 track(s)"),
        "{}",
        out(&o)
    );
    assert!(std::fs::read_to_string(&back)
        .unwrap()
        .starts_with("(kicad_pcb"));
    let o = run(&[
        "import-kicad",
        back.to_str().unwrap(),
        "--out",
        second.to_str().unwrap(),
    ]);
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    assert!(
        out(&o).contains("1 footprint(s), 1 track(s)"),
        "{}",
        out(&o)
    );
}

#[test]
fn export_kicad_needs_both_arguments() {
    assert_eq!(code(&run(&["export-kicad"])), 2);
    assert_eq!(code(&run(&["export-kicad", "board.circuito-pcb"])), 2);
}

#[test]
fn a_kicad_footprint_file_becomes_a_board_with_that_footprint() {
    let dir = scratch("kicad-mod");
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("r.kicad_mod");
    let dst = dir.join("r.circuito-pcb");
    std::fs::write(
        &src,
        r#"(footprint "R_0603" (version 20240108) (layer "F.Cu") (attr smd)
  (pad "1" smd rect (at -0.8 0) (size 0.8 0.9) (layers "F.Cu" "F.Paste" "F.Mask"))
  (pad "2" smd rect (at 0.8 0) (size 0.8 0.9) (layers "F.Cu" "F.Paste" "F.Mask")))"#,
    )
    .unwrap();
    let o = run(&[
        "import-kicad",
        src.to_str().unwrap(),
        "--out",
        dst.to_str().unwrap(),
    ]);
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    assert!(out(&o).contains("1 footprint(s), 2 pad(s)"), "{}", out(&o));
    let o = run(&["drc", dst.to_str().unwrap()]);
    assert!(matches!(code(&o), 0 | 1), "{}", errtext(&o));
}

#[test]
fn a_step_card_runs_the_analysis_once_per_value_and_labels_each_run() {
    let text = "divider\nV1 in 0 10\nR1 in out 1k\nR2 out 0 1k\n.step R2 list 1k 3k\n.op\n";
    let o = run_stdin(&["sim", "-"], text.as_bytes());
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(out.contains("* step R2 = 1k"), "{out}");
    assert!(out.contains("* step R2 = 3k"), "{out}");

    let o = run_stdin(&["sim", "-", "--json"], text.as_bytes());
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    let results = v["results"].as_array().unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[0]["step"]["target"], "R2");
    assert_eq!(results[1]["step"]["value"], 3000.0);
    // V(out) = 10 * 3k / 4k = 7.5 V in the second run.
    let sig = results[1]["signals"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "V(out)")
        .unwrap();
    let got = sig["values"][0].as_f64().unwrap();
    assert!((got - 7.5).abs() < 1e-9, "{got}");
}

#[test]
fn a_step_param_card_runs_the_circuit_read_for_each_parameter_value() {
    let text = "divider\n.param RL=1k\nV1 in 0 10\nR1 in out 1k\nR2 out 0 {RL}\n.step param RL list 1k 3k\n.op\n";
    let o = run_stdin(&["sim", "-", "--json"], text.as_bytes());
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    let results = v["results"].as_array().unwrap();
    assert_eq!(results.len(), 2);
    assert_eq!(results[1]["step"]["target"], "RL");
    let sig = results[1]["signals"]
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "V(out)")
        .unwrap();
    let got = sig["values"][0].as_f64().unwrap();
    assert!((got - 7.5).abs() < 1e-9, "{got}");
}

const MONTE_CARLO: &str = "mc\n.param run=0\nV1 in 0 10\nR1 in out {mc(1k,0.05)}\nR2 out 0 {mc(1k,0.05)}\n.step param run 1 50 1\n.op\n";

#[test]
fn a_monte_carlo_run_prints_the_statistics_after_the_runs() {
    let o = run_stdin(&["sim", "-"], MONTE_CARLO.as_bytes());
    assert!(o.status.success(), "{}", errtext(&o));
    let t = out(&o);
    assert!(t.contains("* step RUN = 50"), "{t}");
    assert!(t.contains("* statistics of .op over 50 of 50 runs"), "{t}");
    assert!(t.contains("* stat V(out): n 50, mean "), "{t}");

    let o = run_stdin(&["sim", "-", "--json"], MONTE_CARLO.as_bytes());
    let v: serde_json::Value = serde_json::from_str(&out(&o)).unwrap();
    let g = &v["statistics"][0];
    assert_eq!(g["runs"], 50);
    let q = g["quantities"]
        .as_array()
        .unwrap()
        .iter()
        .find(|q| q["name"] == "V(out)")
        .unwrap();
    // 50 runs of two 5 % resistors: the mean is 5 V within 0.06 V (5 standard errors of 0.014 V)
    // and no run leaves the corner values.
    assert!((q["mean"].as_f64().unwrap() - 5.0).abs() < 0.06, "{q}");
    assert!(q["min"].as_f64().unwrap() >= 4.75 && q["max"].as_f64().unwrap() <= 5.25);
}

#[test]
fn summary_prints_only_the_statistics_and_needs_a_monte_carlo_netlist() {
    let o = run_stdin(&["sim", "-", "--summary"], MONTE_CARLO.as_bytes());
    assert!(o.status.success(), "{}", errtext(&o));
    let t = out(&o);
    assert!(!t.contains("* step RUN"), "{t}");
    assert!(t.contains("* stat V(out)"), "{t}");
    let o = run_stdin(&["sim", "-", "--summary", "--json"], MONTE_CARLO.as_bytes());
    let v: serde_json::Value = serde_json::from_str(&out(&o)).unwrap();
    assert_eq!(v["results"].as_array().unwrap().len(), 0);
    assert_eq!(v["statistics"][0]["runs"], 50);

    let plain = "d\nV1 in 0 1\nR1 in 0 1k\n.op\n";
    let o = run_stdin(&["sim", "-", "--summary"], plain.as_bytes());
    assert_eq!(code(&o), 1);
    assert!(errtext(&o).contains("--summary needs"), "{}", errtext(&o));
}

#[test]
fn a_step_run_that_fails_is_reported_and_the_others_still_print() {
    let text = "divider\nV1 in 0 10\nR1 in out 1k\nR2 out 0 1k\n.step R2 list 1k 0 3k\n.op\n";
    let o = run_stdin(&["sim", "-", "--csv"], text.as_bytes());
    assert_eq!(o.status.code(), Some(1));
    let err = String::from_utf8_lossy(&o.stderr);
    assert!(err.contains("R2 = 0"), "{err}");
    let out = String::from_utf8_lossy(&o.stdout);
    assert!(
        out.contains("# step R2 = 1k") && out.contains("# step R2 = 3k"),
        "{out}"
    );
}

#[test]
fn a_noise_card_prints_the_density_in_volts_per_root_hertz() {
    let text =
        "div\nV1 in 0 DC 0 AC 1\nR1 in out 10k\nR2 out 0 10k\n.noise V(out) V1 lin 1 1k 1k\n";
    let o = run_stdin(&["sim", "-", "--json"], text.as_bytes());
    assert!(o.status.success(), "{}", String::from_utf8_lossy(&o.stderr));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    let signals = v["results"][0]["signals"].as_array().unwrap();
    let on = signals.iter().find(|s| s["name"] == "onoise").unwrap();
    assert_eq!(on["unit"], "V/sqrt(Hz)");
    // 4 k T (10k || 10k) = 9.12 nV/rtHz at 27 C.
    let got = on["values"][0].as_f64().unwrap();
    assert!((got - 9.1e-9).abs() < 0.1e-9, "{got}");
    let o = run_stdin(&["sim", "-"], text.as_bytes());
    let table = String::from_utf8_lossy(&o.stdout);
    assert!(
        table.contains(".noise V(out) V1") && table.contains("onoise"),
        "{table}"
    );
}

// ---- sim: .meas ---------------------------------------------------------------------------------

const RC_MEAS: &str = "rc\nV1 in 0 AC 1\nR1 in out 1k\nC1 out 0 1u\n.ac dec 400 1 100k\n\
.meas ac fc when db(v(out))=-3.0102999566398 fall=1\n";

fn meas_value(text: &str, name: &str) -> f64 {
    let prefix = format!("meas {name} = ");
    let line = text
        .lines()
        .find(|l| l.contains(&prefix))
        .unwrap_or_else(|| panic!("no `{prefix}` line in:\n{text}"));
    line.split(" = ").nth(1).unwrap().trim().parse().unwrap()
}

#[test]
fn sim_prints_measurements_after_each_result_in_every_format() {
    let fc = 1.0 / (2.0 * std::f64::consts::PI * 1e3 * 1e-6);
    for (flag, comment) in [("table", "* meas"), ("csv", "# meas")] {
        let o = run_stdin(&["sim", "-", "--format", flag], RC_MEAS.as_bytes());
        assert_eq!(code(&o), 0, "{}", errtext(&o));
        let text = out(&o);
        assert!(text.contains(comment), "{text}");
        assert!(rel(meas_value(&text, "fc"), fc) < 1e-6, "{text}");
    }
    let o = run_stdin(&["sim", "-", "--json"], RC_MEAS.as_bytes());
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    let v: serde_json::Value = serde_json::from_str(&out(&o)).unwrap();
    let m = &v["results"][0]["measures"][0];
    assert_eq!(m["name"], "fc");
    assert!(rel(m["value"].as_f64().unwrap(), fc) < 1e-6);
    assert!(m["card"].as_str().unwrap().starts_with(".meas ac fc when"));
}

#[test]
fn a_measurement_that_cannot_be_taken_fails_the_run_but_still_prints_the_rest() {
    let text = format!("{RC_MEAS}.meas ac never when v(out)=5 rise=1\n");
    let o = run_stdin(&["sim", "-", "--csv"], text.as_bytes());
    assert_eq!(code(&o), 1);
    assert!(errtext(&o).contains(".meas never"), "{}", errtext(&o));
    let s = out(&o);
    assert!(s.contains("# meas fc = "), "{s}");
    assert!(s.contains("# meas never FAILED"), "{s}");
}

// ---- sim: .tf -----------------------------------------------------------------------------------

#[test]
fn sim_prints_a_transfer_function_as_one_line_per_number() {
    let net = "div\nV1 in 0 10\nR1 in out 3k\nR2 out 0 1k\n.tf V(out) V1\n";
    let o = run_stdin(&["sim", "-"], net.as_bytes());
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    let text = out(&o);
    for want in ["V(OUT)/V1", "Rin(V1)", "Rout(V(OUT))"] {
        assert!(text.contains(want), "{text}");
    }
    let o = run_stdin(&["sim", "-", "--json"], net.as_bytes());
    let v: serde_json::Value = serde_json::from_str(&out(&o)).unwrap();
    let sigs = v["results"][0]["signals"].as_array().unwrap();
    let rin = sigs.iter().find(|s| s["name"] == "Rin(V1)").unwrap();
    assert!(rel(rin["values"][0].as_f64().unwrap(), 4e3) < 1e-9);
    assert_eq!(rin["unit"], "ohm");
}

// ---- sim: .pz -----------------------------------------------------------------------------------

#[test]
fn sim_lists_the_poles_and_zeros_of_a_high_pass() {
    // C in series then R to ground: pole -1/RC = -1000 rad/s and a zero at the origin.
    let net = "hp\nV1 in 0 1\nC1 in out 1u\nR1 out 0 1k\n.pz V(out) V1\n";
    let o = run_stdin(&["sim", "-", "--json"], net.as_bytes());
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    let v: serde_json::Value = serde_json::from_str(&out(&o)).unwrap();
    let sigs = v["results"][0]["signals"].as_array().unwrap();
    let col = |name: &str| -> Vec<f64> {
        sigs.iter().find(|s| s["name"] == name).unwrap()["values"]
            .as_array()
            .unwrap()
            .iter()
            .map(|x| x.as_f64().unwrap())
            .collect()
    };
    let (re, zero) = (col("Re(s)"), col("zero"));
    assert_eq!(re.len(), 2);
    assert!(rel(re[0], -1000.0) < 1e-9, "{re:?}");
    assert_eq!(zero, vec![0.0, 1.0]);
    assert!(re[1].abs() < 1e-6, "{re:?}");
    let t = run_stdin(&["sim", "-"], net.as_bytes());
    assert!(out(&t).contains("Re(s)"), "{}", out(&t));
}

// ---- sim: .sens ---------------------------------------------------------------------------------

#[test]
fn sim_prints_the_sensitivities_of_a_divider() {
    let net = "div\nV1 in 0 10\nR1 in out 3k\nR2 out 0 1k\n.sens V(out)\n";
    let o = run_stdin(&["sim", "-", "--json"], net.as_bytes());
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    let v: serde_json::Value = serde_json::from_str(&out(&o)).unwrap();
    let sigs = v["results"][0]["signals"].as_array().unwrap();
    let d = sigs.iter().find(|s| s["name"] == "dV(OUT)/dR1").unwrap();
    assert!(rel(d["values"][0].as_f64().unwrap(), -10.0 * 1e3 / 16e6) < 1e-6);
    assert_eq!(d["unit"], "V/ohm");
    let t = run_stdin(&["sim", "-"], net.as_bytes());
    assert!(out(&t).contains("dV(OUT)/dR2"), "{}", out(&t));
}

// ---- sim: .four ---------------------------------------------------------------------------------

const SQUARE_FOUR: &str =
    "sq\nV1 in 0 PULSE(0 1 0 1n 1n 499.999u 1m)\nR1 in 0 1k\n.tran 1u 5m\n.four 1k 5 V(in)\n";

#[test]
fn sim_reports_the_fourier_components_of_the_last_period() {
    let o = run_stdin(&["sim", "-", "--json"], SQUARE_FOUR.as_bytes());
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    let v: serde_json::Value = serde_json::from_str(&out(&o)).unwrap();
    let f = &v["results"][0]["fourier"][0];
    assert_eq!(f["signal"], "V(in)");
    assert!(rel(f["dc"].as_f64().unwrap(), 0.5) < 1e-6);
    let h = f["harmonics"].as_array().unwrap();
    assert_eq!(h.len(), 5);
    assert!(
        rel(
            h[0]["magnitude"].as_f64().unwrap(),
            2.0 / std::f64::consts::PI
        ) < 1e-6
    );
    // Harmonics 2 to 5 of a square wave: odd ones 1/3 and 1/5 of the fundamental.
    let thd = (1.0f64 / 9.0 + 1.0 / 25.0).sqrt() * 100.0;
    assert!(rel(f["thd_percent"].as_f64().unwrap(), thd) < 1e-5);
    let t = run_stdin(&["sim", "-"], SQUARE_FOUR.as_bytes());
    assert!(out(&t).contains("* four V(in): fundamental"), "{}", out(&t));
}

#[test]
fn a_four_card_on_a_run_shorter_than_a_period_fails_the_run() {
    let net = SQUARE_FOUR.replace(".tran 1u 5m", ".tran 1u 200u");
    let o = run_stdin(&["sim", "-"], net.as_bytes());
    assert_eq!(code(&o), 1);
    assert!(errtext(&o).contains(".four V(in)"), "{}", errtext(&o));
    assert!(out(&o).contains("four V(in) FAILED"), "{}", out(&o));
}

// ---- fill -----------------------------------------------------------------------------------

/// The sample board with a GND zone over its whole top layer.
fn board_with_gnd_zone(name: &str) -> String {
    use circuito_pcb::board::{Board, Id, NetId, Thermal, Zone};
    use circuito_pcb::geom::{Point, Region};
    use circuito_pcb::layer::Layer;
    let mut board =
        Board::from_json(&std::fs::read_to_string(sample_board_path()).unwrap()).unwrap();
    let id = Id(board.next_id().0 + 100);
    let outline = Region::polygon(vec![
        Point::new(0, 0),
        Point::new(30_000_000, 0),
        Point::new(30_000_000, 20_000_000),
        Point::new(0, 20_000_000),
    ])
    .unwrap();
    board.zones.push(Zone {
        id,
        net: Some(NetId(2)),
        layer: Layer::FCu,
        outline,
        clearance: 300_000,
        min_width: 200_000,
        thermal: Thermal::default(),
        priority: 0,
        filled: vec![],
    });
    let path = scratch(name);
    std::fs::write(&path, board.to_json().unwrap()).unwrap();
    path.to_string_lossy().into_owned()
}

#[test]
fn fill_writes_a_board_that_passes_the_design_rules() {
    let input = board_with_gnd_zone("zone-in.circuito-pcb");
    let output = scratch("zone-out.circuito-pcb");
    let o = run(&["fill", &input, "--out", output.to_str().unwrap()]);
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    assert!(out(&o).contains("1 zone(s) filled"), "{}", out(&o));
    assert!(out(&o).contains("1 piece(s)"), "{}", out(&o));
    let filled =
        circuito_pcb::board::Board::from_json(&std::fs::read_to_string(&output).unwrap()).unwrap();
    assert!(!filled.zones[0].filled.is_empty());
    let o = run(&["drc", output.to_str().unwrap()]);
    assert_eq!(code(&o), 0, "{}\n{}", out(&o), errtext(&o));
}

#[test]
fn fill_refuses_bad_usage_and_bad_files() {
    let o = run(&["fill", &sample_board_path()]);
    assert_eq!(code(&o), 2);
    assert!(errtext(&o).contains("--out"));
    let o = run_stdin(
        &[
            "fill",
            "-",
            "--out",
            scratch("never.json").to_str().unwrap(),
        ],
        b"{ not json",
    );
    assert_eq!(code(&o), 1);
    let o = run(&[
        "fill",
        &sample_board_path(),
        "--out",
        "x",
        "--profile",
        "nope",
    ]);
    assert_eq!(code(&o), 1);
    assert!(errtext(&o).contains("unknown profile"));
}

// ---- route ----------------------------------------------------------------------------------

/// A 40 x 20 mm board with a via of net B in the middle and nets A and B.
fn board_with_a_via(name: &str) -> String {
    use circuito_pcb::board::{Board, Net, NetId, Outline, DEFAULT_CLASS};
    use circuito_pcb::geom::Point;
    let mut board = Board::new("route", 2).unwrap();
    board.outline = Some(Outline::rectangle(0, 0, 40_000_000, 20_000_000));
    for (i, n) in ["A", "B"].iter().enumerate() {
        board.nets.push(Net {
            id: NetId(i as u32 + 1),
            name: n.to_string(),
            class: DEFAULT_CLASS.to_string(),
        });
    }
    circuito_pcb::edit::add_via(
        &mut board,
        Some(NetId(2)),
        Point::new(20_000_000, 10_000_000),
        800_000,
        400_000,
    )
    .unwrap();
    let path = scratch(name);
    std::fs::write(&path, board.to_json().unwrap()).unwrap();
    path.to_string_lossy().into_owned()
}

#[test]
fn route_goes_round_a_via_and_the_result_passes_the_design_rules() {
    let input = board_with_a_via("route-in.circuito-pcb");
    let output = scratch("route-out.circuito-pcb");
    let o = run(&[
        "route",
        &input,
        "--out",
        output.to_str().unwrap(),
        "--net",
        "A",
        "--from",
        "5,10",
        "--to",
        "35,10",
    ]);
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    assert!(out(&o).contains("track(s)"), "{}", out(&o));
    let routed =
        circuito_pcb::board::Board::from_json(&std::fs::read_to_string(&output).unwrap()).unwrap();
    assert!(routed.tracks.len() >= 3, "it went round the via");
    let o = run(&["drc", output.to_str().unwrap(), "--json"]);
    let text = out(&o);
    assert!(!text.contains("clearance.track_via"), "{text}");
    assert!(!text.contains("short.circuit"), "{text}");
}

/// A 50 x 50 mm board: a wall of GND tracks at x = 25 with a 1.2 mm gap, and a track of net B
/// running through the middle of the gap.
fn board_with_a_channel(name: &str) -> String {
    use circuito_pcb::board::{Board, Net, NetId, Outline, DEFAULT_CLASS};
    use circuito_pcb::geom::Point;
    use circuito_pcb::layer::Layer;
    let mut board = Board::new("shove", 2).unwrap();
    board.outline = Some(Outline::rectangle(0, 0, 50_000_000, 50_000_000));
    for (i, n) in ["A", "B", "GND"].iter().enumerate() {
        board.nets.push(Net {
            id: NetId(i as u32 + 1),
            name: n.to_string(),
            class: DEFAULT_CLASS.to_string(),
        });
    }
    let mm = 1_000_000;
    for (net, a, b) in [
        (3, (25 * mm, 600_000), (25 * mm, 24_400_000)),
        (3, (25 * mm, 25_600_000), (25 * mm, 49_400_000)),
        (2, (15 * mm, 25 * mm), (35 * mm, 25 * mm)),
    ] {
        circuito_pcb::edit::add_route(
            &mut board,
            Some(NetId(net)),
            Layer::FCu,
            200_000,
            &[Point::new(a.0, a.1), Point::new(b.0, b.1)],
        )
        .unwrap();
    }
    let path = scratch(name);
    std::fs::write(&path, board.to_json().unwrap()).unwrap();
    path.to_string_lossy().into_owned()
}

#[test]
fn route_shove_lays_a_track_in_the_way_again_and_plain_route_refuses() {
    let input = board_with_a_channel("shove-in.circuito-pcb");
    let output = scratch("shove-out.circuito-pcb");
    let out_path = output.to_str().unwrap();
    let base = [
        "route", &input, "--out", out_path, "--net", "A", "--width", "0.2", "--from", "5,25",
        "--to", "45,25",
    ];
    let plain = run(&base);
    assert_ne!(code(&plain), 0, "no way without the shove");
    let mut shoved = base.to_vec();
    shoved.push("--shove");
    let o = run(&shoved);
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    assert!(errtext(&o).contains("laid again"), "{}", errtext(&o));
    let o = run(&["drc", out_path, "--json"]);
    let text = out(&o);
    assert!(!text.contains("clearance.track_track"), "{text}");
    assert!(!text.contains("short.circuit"), "{text}");
}

#[test]
fn route_refuses_bad_usage_and_blocked_ends() {
    let input = board_with_a_via("route-bad.circuito-pcb");
    let output = scratch("route-bad-out.circuito-pcb");
    let out_path = output.to_str().unwrap();
    // missing --to
    assert_eq!(
        code(&run(&["route", &input, "--out", out_path, "--from", "1,1"])),
        2
    );
    // an unknown net, a bad point, a bad layer
    for args in [
        vec!["--net", "NOPE", "--from", "5,10", "--to", "35,10"],
        vec!["--from", "5;10", "--to", "35,10"],
        vec!["--layer", "Nope", "--from", "5,10", "--to", "35,10"],
        // an end on top of the via
        vec!["--net", "A", "--from", "20,10", "--to", "35,10"],
        // outside the board
        vec!["--net", "A", "--from", "-5,10", "--to", "35,10"],
    ] {
        let mut a = vec!["route", input.as_str(), "--out", out_path];
        a.extend(args.iter().copied());
        let o = run(&a);
        assert_eq!(code(&o), 1, "{args:?}: {}", errtext(&o));
        assert!(!errtext(&o).is_empty());
    }
}

// ---- include ----------------------------------------------------------------------------------

#[test]
fn sim_reads_included_files_from_the_netlist_folder_only() {
    let dir = scratch("include-dir");
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    std::fs::write(dir.join("sub/d.mod"), ".model DX D(IS=1e-12)\n").unwrap();
    std::fs::write(
        dir.join("main.cir"),
        "t\n.include sub/d.mod\nV1 a 0 1\nR1 a b 1k\nD1 b 0 DX\n.op\n",
    )
    .unwrap();
    let o = run(&["sim", dir.join("main.cir").to_str().unwrap()]);
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    assert!(out(&o).contains("V(b)"), "{}", out(&o));
    // A file beside a sibling folder, outside the netlist's folder, is refused.
    let outside = scratch("include-outside.mod");
    std::fs::write(&outside, ".model DX D(IS=1e-12)\n").unwrap();
    std::fs::write(
        dir.join("bad.cir"),
        format!(
            "t\n.include {}\nV1 a 0 1\nR1 a b 1k\nD1 b 0 DX\n.op\n",
            outside.display()
        ),
    )
    .unwrap();
    let o = run(&["sim", dir.join("bad.cir").to_str().unwrap()]);
    assert_ne!(code(&o), 0);
    assert!(
        errtext(&o).contains("outside the folder"),
        "{}",
        errtext(&o)
    );
    // Standard input cannot include anything.
    let o = run_stdin(&["sim", "-"], b"t\n.include x.mod\n.op\n");
    assert_ne!(code(&o), 0);
    assert!(errtext(&o).contains("standard input"), "{}", errtext(&o));
}

#[test]
fn include_root_widens_the_folder_includes_may_come_from() {
    let root = scratch("include-root");
    std::fs::create_dir_all(root.join("lib")).unwrap();
    std::fs::create_dir_all(root.join("ex/one")).unwrap();
    std::fs::write(root.join("lib/d.mod"), ".model DX D(IS=1e-12)\n").unwrap();
    std::fs::write(
        root.join("ex/one/main.cir"),
        "t\n.include ../../lib/d.mod\nV1 a 0 1\nR1 a b 1k\nD1 b 0 DX\n.op\n",
    )
    .unwrap();
    let main = root.join("ex/one/main.cir");
    let main = main.to_str().unwrap();
    // Without the option the file above the netlist is refused and the message names the way out.
    let o = run(&["sim", main]);
    assert_ne!(code(&o), 0);
    assert!(errtext(&o).contains("--include-root"), "{}", errtext(&o));
    // With it, anything under the given folder is readable.
    let o = run(&["sim", main, "--include-root", root.to_str().unwrap()]);
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    assert!(out(&o).contains("V(b)"), "{}", out(&o));
    // A folder that does not contain the file still refuses it.
    let o = run(&[
        "sim",
        main,
        "--include-root",
        root.join("ex").to_str().unwrap(),
    ]);
    assert_ne!(code(&o), 0);
    assert!(
        errtext(&o).contains("outside the --include-root"),
        "{}",
        errtext(&o)
    );
}

/// `divider.circuito` with two variants, written next to the test outputs.
fn variant_schematic() -> String {
    static FILE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    FILE.get_or_init(write_variant_schematic).clone()
}

fn write_variant_schematic() -> String {
    let text = std::fs::read_to_string(example("divider.circuito")).unwrap();
    let mut v: serde_json::Value = serde_json::from_str(&text).unwrap();
    v["variants"] = serde_json::json!([
        {"name": "Lean", "note": "no R2, bigger R1",
         "changes": {"R2": {"fitted": false}, "R1": {"value": "100k"}, "R99": {"fitted": false}}},
        {"name": "Wide", "changes": {"R2": {"value": "10k"}}}
    ]);
    let path = scratch("divider-variants.circuito");
    std::fs::write(&path, serde_json::to_string_pretty(&v).unwrap()).unwrap();
    path.to_string_lossy().into_owned()
}

#[test]
fn a_variant_changes_the_netlist_and_the_drawing_stays() {
    let file = variant_schematic();
    let base = run(&["netlist", &file]);
    assert_eq!(code(&base), 0, "{}", errtext(&base));
    assert!(out(&base).contains("R2 OUT 0 2.2k"), "{}", out(&base));
    let wide = run(&["netlist", &file, "--variant", "wide"]);
    assert_eq!(code(&wide), 0, "{}", errtext(&wide));
    assert!(out(&wide).contains("R2 OUT 0 10k"), "{}", out(&wide));
    let lean = run(&["netlist", &file, "--variant=Lean"]);
    assert_eq!(code(&lean), 0, "{}", errtext(&lean));
    assert!(!out(&lean).contains("R2 "), "{}", out(&lean));
    assert!(out(&lean).contains("R1 IN OUT 100k"), "{}", out(&lean));
    assert!(
        errtext(&lean).contains("R99"),
        "a stale change is a warning: {}",
        errtext(&lean)
    );
}

#[test]
fn a_variant_runs_in_the_simulator_and_gives_the_other_answer() {
    let file = variant_schematic();
    let value = |args: &[&str]| -> f64 {
        let o = run(args);
        assert_eq!(code(&o), 0, "{}", errtext(&o));
        let sections = csv_sections(&out(&o));
        let (_, header, rows) = sections.first().unwrap();
        let col = header.iter().position(|h| h == "V(OUT)").unwrap();
        rows[0][col]
    };
    let base = value(&["sim", &file, "--csv"]);
    let wide = value(&["sim", &file, "--csv", "--variant", "Wide"]);
    // 10 V * R2 / (R1 + R2): 2.2k gives 6.875 V, 10k gives 9.0909 V.
    assert!((base - 6.875).abs() < 1e-6, "{base}");
    assert!((wide - 90.0 / 9.9).abs() < 1e-6, "{wide}");
}

#[test]
fn an_unknown_variant_lists_the_ones_there_are_and_a_deck_has_none() {
    let file = variant_schematic();
    let o = run(&["erc", &file, "--variant", "nope"]);
    assert_eq!(code(&o), 1);
    assert!(errtext(&o).contains("Lean, Wide"), "{}", errtext(&o));
    let deck = run(&["sim", &example("rc-lowpass.cir"), "--variant", "x"]);
    assert_eq!(code(&deck), 1);
    assert!(
        errtext(&deck).contains("SPICE netlist"),
        "{}",
        errtext(&deck)
    );
}

#[test]
fn a_board_marked_do_not_populate_leaves_the_part_out_unless_the_variant_fits_it() {
    let text = std::fs::read_to_string(example("demo-board.circuito-pcb")).unwrap();
    let mut board = circuito_pcb::board::Board::from_json(&text).unwrap();
    let r2 = board.footprints.iter_mut().find(|f| f.reference == "R2");
    r2.expect("the demo board has an R2").dnp = true;
    let dir = scratch("do-not-populate");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("dnp.circuito-pcb");
    std::fs::write(&file, board.to_json().unwrap()).unwrap();
    let file = file.to_str().unwrap();
    let listed = |csv: &str| csv.split([',', ' ', '\n']).any(|w| w == "R2");

    let o = run(&["bom", file]);
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    assert!(!listed(&out(&o)), "{}", out(&o));
    assert!(errtext(&o).contains("(R2)"), "{}", errtext(&o));

    // The schematic does not overrule the board by staying silent; a variant that fits R2 does.
    let text = std::fs::read_to_string(example("divider.circuito")).unwrap();
    let mut v: serde_json::Value = serde_json::from_str(&text).unwrap();
    v["variants"] = serde_json::json!([{"name": "Full", "changes": {"R2": {"fitted": true}}}]);
    let sch = dir.join("full.circuito");
    std::fs::write(&sch, v.to_string()).unwrap();
    let sch = sch.to_str().unwrap();
    let o = run(&["bom", file, "--schematic", sch]);
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    assert!(!listed(&out(&o)), "{}", out(&o));
    let o = run(&["bom", file, "--schematic", sch, "--variant", "Full"]);
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    assert!(listed(&out(&o)), "{}", out(&o));
}

#[test]
fn a_repeated_reference_is_a_warning_of_the_bom_not_a_refusal() {
    let text = std::fs::read_to_string(example("demo-board.circuito-pcb")).unwrap();
    let mut board = circuito_pcb::board::Board::from_json(&text).unwrap();
    let first = board.footprints[0].reference.clone();
    board.footprints[1].reference = first.clone();
    let dir = scratch("repeated-reference");
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("twice.circuito-pcb");
    std::fs::write(&file, board.to_json().unwrap()).unwrap();
    let o = run(&["bom", file.to_str().unwrap()]);
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    assert!(out(&o).starts_with("Qty,Value,Package,References\n"));
    let said = format!("reference {first} is used by 2 footprints");
    assert_eq!(errtext(&o).matches(&said).count(), 1, "{}", errtext(&o));
}

#[test]
fn the_bom_follows_the_variant_and_the_gerbers_lose_the_paste() {
    let file = variant_schematic();
    let board = example("demo-board.circuito-pcb");
    let plain = run(&["bom", &board]);
    assert_eq!(code(&plain), 0, "{}", errtext(&plain));
    assert!(out(&plain).contains("R2"), "{}", out(&plain));
    let lean = run(&["bom", &board, "--schematic", &file, "--variant", "Lean"]);
    assert_eq!(code(&lean), 0, "{}", errtext(&lean));
    let text = out(&lean);
    assert!(
        !text.split([' ', ',', '"', '\n']).any(|w| w == "R2"),
        "{text}"
    );
    assert!(text.contains("100k"), "{text}");
    assert!(
        errtext(&lean).contains("R99"),
        "a part the board lacks is a warning: {}",
        errtext(&lean)
    );
    let dir = scratch("lean-fab");
    let _ = std::fs::remove_dir_all(&dir);
    let g = run(&[
        "gerber",
        &board,
        "--out",
        &dir.to_string_lossy(),
        "--schematic",
        &file,
        "--variant",
        "Lean",
    ]);
    assert_eq!(code(&g), 0, "{}", errtext(&g));
    let pos = std::fs::read_to_string(dir.join("amplifier-demo-pos.csv")).unwrap();
    assert!(!pos.lines().any(|l| l.starts_with("R2,")), "{pos}");
}

#[test]
fn fix_widens_a_narrow_track_and_only_lowers_a_rule_when_asked() {
    use circuito_pcb::board::Board;
    // a narrow track in the sample board: widening it is a fix that changes copper
    let mut board =
        Board::from_json(&std::fs::read_to_string(sample_board_path()).unwrap()).unwrap();
    let id = board.tracks.first().unwrap().id;
    board.tracks.first_mut().unwrap().width = 100_000;
    let src = scratch("narrow.circuito-pcb");
    std::fs::write(&src, board.to_json().unwrap()).unwrap();
    let before = run(&["drc", src.to_str().unwrap()]);
    assert!(out(&before).contains("track.width"), "{}", out(&before));
    let dst = scratch("narrow-fixed.circuito-pcb");
    let o = run(&["fix", src.to_str().unwrap(), "-o", dst.to_str().unwrap()]);
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    let text = out(&o);
    assert!(
        text.contains(&format!("track {} widened", id.0)) && text.contains("0 finding(s) left"),
        "{text}"
    );
    let after = run(&["drc", dst.to_str().unwrap()]);
    assert_eq!(code(&after), 0, "{}", out(&after));

    // a clearance finding that no copper fix clears stays unless --relax is given
    let file = board_with_planted_violation("planted-fix.circuito-pcb");
    let dst = scratch("planted-fixed.circuito-pcb");
    let o = run(&["fix", &file, "-o", dst.to_str().unwrap()]);
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    assert!(!errtext(&o).contains("lowered"), "{}", errtext(&o));
    let o = run(&[
        "fix",
        &file,
        "-o",
        dst.to_str().unwrap(),
        "--code",
        "clearance.track_track",
        "--relax",
    ]);
    assert_eq!(code(&o), 0, "{}", errtext(&o));
    let after = run(&["drc", dst.to_str().unwrap()]);
    let clearance_left = out(&after).contains("clearance.track_track");
    assert!(
        !clearance_left,
        "the finding is gone after --relax: {}",
        out(&after)
    );
    // an unknown code is a usage error, not a silent no-op
    let o = run(&["fix", &file, "-o", dst.to_str().unwrap(), "--code", "nope"]);
    assert_ne!(code(&o), 0);
}

#[test]
fn plc_run_follows_the_motor_example_and_is_reproducible() {
    let st = example("plc/motor-start-stop.st");
    let csv = example("plc/motor-start-stop.csv");
    let a = run(&["plc", "run", &st, "--inputs", &csv, "--csv"]);
    assert!(a.status.success(), "{}", errtext(&a));
    let text = out(&a);
    let head: Vec<&str> = text.lines().next().unwrap().split(',').collect();
    let col = |n: &str| head.iter().position(|h| *h == n).unwrap();
    let rows: Vec<Vec<&str>> = text
        .lines()
        .skip(1)
        .map(|l| l.split(',').collect())
        .collect();
    let at = |t: &str| rows.iter().find(|r| r[0] == t).unwrap();
    // Start pressed at 100 ms: the contactor pulls in 3 s later, not before.
    assert_eq!(at("3090")[col("CONTACTOR")], "0");
    assert_eq!(at("3100")[col("CONTACTOR")], "1");
    assert_eq!(at("3100")[col("STARTS")], "1");
    // Stop at 5 s drops it; the overload at 8 s cancels the second start before its 3 s are up.
    assert_eq!(at("5000")[col("CONTACTOR")], "0");
    assert_eq!(at("9080")[col("STARTS")], "1");
    assert_eq!(rows.len(), 1100);
    let b = run(&["plc", "run", &st, "--inputs", &csv, "--csv"]);
    assert_eq!(out(&b), text);
}

#[test]
fn plc_run_reads_a_ladder_file_and_matches_the_structured_text_motor() {
    let table = example("plc/motor-start-stop.csv");
    let ld = run(&[
        "plc",
        "run",
        &example("plc/motor-start-stop.ld"),
        "--inputs",
        &table,
        "--csv",
    ]);
    assert!(ld.status.success(), "{}", errtext(&ld));
    let st = run(&[
        "plc",
        "run",
        &example("plc/motor-start-stop.st"),
        "--inputs",
        &table,
        "--csv",
    ]);
    let pick = |text: &str, name: &str| -> Vec<String> {
        let head: Vec<&str> = text.lines().next().unwrap().split(',').collect();
        let c = head.iter().position(|h| *h == name).unwrap();
        text.lines()
            .skip(1)
            .map(|l| l.split(',').nth(c).unwrap().to_string())
            .collect()
    };
    for name in ["CONTACTOR", "READY", "COUNT.CV"] {
        assert_eq!(pick(&out(&ld), name), pick(&out(&st), name), "{name}");
    }
    assert!(
        out(&ld).contains("RUNG_2"),
        "the rung power flow is a column"
    );
}

#[test]
fn plc_run_tank_example_with_user_units_matches_an_independent_model() {
    let st = example("plc/tank-hysteresis.st");
    let csv = example("plc/tank-hysteresis.csv");
    let o = run(&["plc", "run", &st, "--inputs", &csv, "--csv"]);
    assert!(o.status.success(), "{}", errtext(&o));
    let text = out(&o);
    let head: Vec<&str> = text.lines().next().unwrap().split(',').collect();
    let col = |n: &str| head.iter().position(|h| *h == n).unwrap();
    let inputs = std::fs::read_to_string(&csv).unwrap();
    let ma: Vec<f64> = inputs.lines().skip(1).map(|l| l.parse().unwrap()).collect();
    let rows: Vec<Vec<&str>> = text
        .lines()
        .skip(1)
        .map(|l| l.split(',').collect())
        .collect();
    assert_eq!(rows.len(), ma.len());
    // The same control written here in plain Rust: scale 4-20 mA to 0-100 %, then a hysteresis
    // that starts at or below 25 % and stops at or above 85 %.
    let mut pump = false;
    let mut switches = 0;
    for (k, (row, ma)) in rows.iter().zip(&ma).enumerate() {
        let pct = ((ma - 4.0) * 100.0 / 16.0).clamp(0.0, 100.0);
        let was = pump;
        if pct <= 25.0 {
            pump = true;
        } else if pct >= 85.0 {
            pump = false;
        }
        switches += usize::from(was != pump);
        let got: f64 = row[col("LEVEL_PCT")].parse().unwrap();
        assert!((got - pct).abs() < 1e-9, "scan {k}: {got} vs {pct}");
        assert_eq!(row[col("PUMP")], if pump { "1" } else { "0" }, "scan {k}");
    }
    assert_eq!(switches, 2, "the pump starts once and stops once");
    // The alarm follows 2 s below 10 %, and holds its elapsed time at the preset.
    let alarm_at = rows
        .iter()
        .position(|r| r[col("LOW_ALARM")] == "1")
        .unwrap();
    let below_at = ma
        .iter()
        .position(|m| (m - 4.0) * 100.0 / 16.0 < 10.0)
        .unwrap();
    assert_eq!(alarm_at - below_at, 200, "2 s at 10 ms per scan");
}

#[test]
fn plc_run_reports_bad_programs_and_bad_arguments() {
    let bad = scratch("bad.st");
    std::fs::write(&bad, "PROGRAM p VAR x : INT; END_VAR x := y; END_PROGRAM").unwrap();
    let o = run(&["plc", "run", bad.to_str().unwrap(), "--scans", "3"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(
        errtext(&o).contains("line 1") && errtext(&o).contains("not declared"),
        "{}",
        errtext(&o)
    );
    let st = example("plc/motor-start-stop.st");
    let o = run(&["plc", "run", &st]);
    assert_eq!(o.status.code(), Some(1));
    assert!(errtext(&o).contains("--scans"), "{}", errtext(&o));
    let o = run(&["plc", "run", &st, "--scans", "2", "--cycle", "0ms"]);
    assert_eq!(o.status.code(), Some(1));
    let o = run(&[
        "plc", "run", &st, "--scans", "2", "--cycle", "5ms", "--json",
    ]);
    assert!(o.status.success(), "{}", errtext(&o));
    assert!(out(&o).contains("\"time_ms\":5.0"), "{}", out(&o));
    let o = run(&["plc", "stop"]);
    assert_eq!(o.status.code(), Some(2));
}
