// SPDX-License-Identifier: MIT OR Apache-2.0
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use circuito_core::netlist::{Analysis, Element, ModelKind, Sweep};
use circuito_spice::{parse, write};

const FULL: &str = "\
Full featured netlist
* a comment line
.param rval=4.7k fc={1/(2*pi*rval*100n)}
.options reltol=1e-4 abstol=1p
.model DMOD D(IS=1e-14 RS=0.5 CJO=2p)
.model QN NPN (IS=1e-15 BF=150 VAF=80)
.model MN NMOS(VTO=0.8 KP=100u LAMBDA=0.02)
.model SW1 SW(VT=1 VH=0.1 RON=1 ROFF=1meg)
.model OA OPAMP(GAIN=1e5 VMAX=12 VMIN=-12)
.subckt DIV in out ; the divider
R1 in out {rval}
R2 out 0 {rval*2}
.ends DIV
V1 in 0 DC 0 AC 1 SIN(0 1 1k)   ; source
VP p 0 PULSE(0 5 0 1n 1n 5u
+ 10u)
I1 0 n1 PWL(0 0 1m 1m)
R1 in out {rval}
C1 out 0 100n IC=0
L1 out x 10m
L2 y 0 10m
K1 L1 L2 0.9
D1 out 0 DMOD AREA=2
E1 e 0 out 0 10
G1 g 0 out 0 1m
F1 f 0 V1 2
H1 h 0 V1 100
S1 out s in 0 SW1
Q1 c b 0 QN
M1 d g 0 0 MN W=10u L=1u
U1 b out o OA
X1 in mid DIV
.op
.dc V1 0 5 0.5
.ac dec 10 1 1meg
.tran 1u 1m 0 10n uic
.end
ignored after end
";

#[test]
fn parses_a_full_netlist() {
    let p = parse(FULL).unwrap();
    let n = &p.netlist;
    assert_eq!(n.title, "Full featured netlist");
    assert_eq!(n.elements.len(), 18);
    assert_eq!(n.models.len(), 5);
    assert_eq!(n.models["QN"].kind, ModelKind::Npn);
    assert_eq!(n.models["QN"].params["BF"], 150.0);
    assert_eq!(n.subckts["DIV"].elements.len(), 2);
    assert_eq!(n.analyses.len(), 4);
    assert_eq!(n.options["RELTOL"], 1e-4);
    let fc = n.params.iter().find(|(k, _)| k == "FC").unwrap().1;
    assert!((fc - 1.0 / (2.0 * std::f64::consts::PI * 4700.0 * 100e-9)).abs() < 1e-6);
    match n.element("R1").unwrap() {
        Element::Resistor { value, .. } => assert_eq!(*value, 4700.0),
        e => panic!("{e:?}"),
    }
    assert!(matches!(
        n.analyses[2],
        Analysis::Ac {
            sweep: Sweep::Dec,
            points: 10,
            ..
        }
    ));
    assert!(matches!(
        n.analyses[3],
        Analysis::Tran {
            uic: true,
            tmax: Some(_),
            ..
        }
    ));
    // Continuation line joined.
    assert!(
        matches!(n.element("VP").unwrap(), Element::VSource { source, .. } if source.wave.is_some())
    );
    n.validate().unwrap();
    let flat = n.flatten().unwrap();
    assert!(flat.elements.iter().any(|e| e.name() == "R1.X1"));
}

#[test]
fn write_then_parse_is_identity() {
    let a = parse(FULL).unwrap().netlist;
    let text = write(&a).unwrap();
    let b = parse(&text)
        .unwrap_or_else(|e| panic!("{e}\n{text}"))
        .netlist;
    assert_eq!(a, b, "\n{text}");
    // Stable: writing again gives the same text.
    assert_eq!(text, write(&b).unwrap());
}

#[test]
fn flattened_netlist_round_trips_too() {
    let a = parse(FULL).unwrap().netlist.flatten().unwrap();
    let text = write(&a).unwrap();
    let b = parse(&text).unwrap().netlist;
    assert_eq!(a, b);
}

#[test]
fn case_insensitive_and_suffixes() {
    let p = parse("t\nr1 A b 2K2\nR2 b 0 4k7\nC1 B 0 10N\nv1 a 0 5\n.END\n").unwrap();
    let n = p.netlist;
    assert_eq!(n.nodes.len(), 3); // 0, A, b
    assert!(
        matches!(n.element("R1").unwrap(), Element::Resistor { value, .. } if *value == 2200.0)
    );
    assert!(
        matches!(n.element("r2").unwrap(), Element::Resistor { value, .. } if *value == 4700.0)
    );
}

#[test]
fn comments_and_continuations() {
    let p =
        parse("title\n* c\nR1 a 0 1k ; trailing\nR2 a 0 $ dollar comment\n+ 2k\n\n  \nV1 a 0 1\n")
            .unwrap();
    assert!(
        matches!(p.netlist.element("R2").unwrap(), Element::Resistor { value, .. } if *value == 2000.0)
    );
    let p = parse("t\nR1 a 0 1k\r\nV1 a 0 1\r\n.end\r\n").unwrap();
    assert_eq!(p.netlist.elements.len(), 2);
}

#[test]
fn ignored_commands_warn() {
    let p = parse("t\nV1 a 0 1\nR1 a 0 1k\n.print tran v(a)\n.plot ac vdb(a)\n.options foo\n.op\n")
        .unwrap();
    assert_eq!(p.warnings.len(), 3);
    assert_eq!(p.warnings[0].line, 4);
    assert!(p.warnings[0].message.contains(".print"));
}

fn fail(text: &str) -> String {
    parse(text).unwrap_err().to_string()
}

#[test]
fn errors_carry_line_numbers_and_say_what_to_do() {
    let e = fail("t\nV1 a 0 1\nR1 a 0 abc\n");
    assert!(
        e.starts_with("line 3:") && e.contains("R1") && e.contains("resistance"),
        "{e}"
    );
    let e = fail("t\nR1 a 0\n");
    assert!(e.starts_with("line 2:") && e.contains("too few"), "{e}");
    let e = fail("t\nD1 a 0 NOPE\n");
    assert!(
        e.starts_with("line 2:") && e.contains("model `NOPE`"),
        "{e}"
    );
    let e = fail("t\nR1 a 0 1k\nR1 b 0 1k\n");
    assert!(e.starts_with("line 3:") && e.contains("duplicate"), "{e}");
    let e = fail("t\nR1 a 0 {nope*2}\n");
    assert!(e.starts_with("line 2:") && e.contains("nope"), "{e}");
    let e = fail("t\nR1 a 0 {1+}\n");
    assert!(e.contains("line 2"), "{e}");
    let e = fail("t\nR1 a 0 {1+2\n");
    assert!(e.contains("no matching"), "{e}");
    let e = fail("t\nR1 a 0 1k\n.tran 1u\n");
    assert!(e.starts_with("line 3:") && e.contains(".tran"), "{e}");
    let e = fail("t\nR1 a 0 1k\n.dc V9 0 1 0.1\n");
    assert!(e.contains("V9"), "{e}");
    let e = fail("t\nZ1 a 0 1\n");
    assert!(e.contains("unsupported element"), "{e}");
    let e = fail("t\n.subckt A p\nR1 p 0 1\n");
    assert!(e.contains("never closed"), "{e}");
    let e = fail("t\n.ends\n");
    assert!(e.contains("without"), "{e}");
    let e = fail("t\n+ stray\n");
    assert!(e.contains("continuation"), "{e}");
    let e = fail("t\nF1 a 0 R1 2\nR1 a 0 1\n");
    assert!(e.contains("voltage source"), "{e}");
    let e = fail("t\nK1 L1 L2 0.5\n");
    assert!(e.contains("L1"), "{e}");
    let e = fail("t\n.model M NMOS(LEVEL=2)\n");
    assert!(e.contains("levels 1 and 3"), "{e}");
    let e = fail("t\nX1 a b SUB\n");
    assert!(e.contains("SUB"), "{e}");
    let e = fail("t\n.subckt S a b\n.subckt T c\n");
    assert!(e.contains("nested"), "{e}");
    // Parameters are read now; an unclosed parametrised definition is still an error.
    let e = fail("t\n.subckt S a b params: w=1\n");
    assert!(e.contains("never closed"), "{e}");
    let e = fail("t\n.subckt S a b params: w=\n.ends\n");
    assert!(e.contains("empty value"), "{e}");
    let e = fail("t\nR1 a 0 0\n");
    assert!(e.contains("zero"), "{e}");
}

#[test]
fn include_is_rejected_and_never_reads_files() {
    for cmd in [
        ".include /etc/passwd",
        ".inc other.cir",
        ".lib models.lib typ",
        ".INCLUDE \"x.cir\"",
    ] {
        let e = fail(&format!("t\n{cmd}\nR1 a 0 1\n"));
        assert!(
            e.contains("not supported") && e.contains("never reads other files"),
            "{e}"
        );
        assert!(e.starts_with("line 2:"));
    }
}

#[test]
fn hostile_inputs_are_errors_not_panics() {
    assert!(parse("").is_ok() || parse("").is_err());
    assert!(parse("\0").is_err());
    let long = format!("t\nR1 a 0 {}\n", "9".repeat(70_000));
    assert!(parse(&long).is_err());
    let many = format!("t\n{}", "R1 a 0 1\n".repeat(10));
    assert!(parse(&many).is_err()); // duplicates
    let deep = format!("t\n.param x={}1{}\n", "(".repeat(5000), ")".repeat(5000));
    assert!(parse(&deep).is_err());
    let braces = format!("t\nR1 a 0 {}\n", "{".repeat(3000));
    assert!(parse(&braces).is_err());
    let huge_tran = parse("t\nR1 a 0 1\n.ac dec 100000 1 1e300\n");
    assert!(huge_tran.is_err());
    assert!(parse("t\n.ac dec 1.5 1 1k\n").is_err());
    assert!(parse("t\nV1 a 0 PWL(0 0 1)\n").is_err());
    // A million-point sweep is capped, not allocated.
    assert!(parse("t\nV1 a 0 1\n.dc V1 0 1e9 1e-9\n").is_err());
    // Unicode and odd bytes.
    let _ = parse("t\nR1 é 0 1k\n");
    let _ = parse("t\nR1 a 0 1µ\n");
}

#[test]
fn truncations_and_mutations_never_panic() {
    for len in 0..FULL.len() {
        if FULL.is_char_boundary(len) {
            let _ = parse(&FULL[..len]);
        }
    }
    let bytes = FULL.as_bytes();
    for i in (0..bytes.len()).step_by(3) {
        for repl in *b"(){}=+*.0\\e-" {
            let mut m = bytes.to_vec();
            m[i] = repl;
            if let Ok(s) = String::from_utf8(m) {
                let _ = parse(&s);
            }
        }
    }
    // Every written result of a successful mutation reads back identically.
    let mut ok = 0;
    for i in (0..bytes.len()).step_by(11) {
        let mut m = bytes.to_vec();
        m[i] = b'1';
        if let Ok(s) = String::from_utf8(m) {
            if let Ok(p) = parse(&s) {
                let text = write(&p.netlist).unwrap();
                assert_eq!(parse(&text).unwrap().netlist, p.netlist);
                ok += 1;
            }
        }
    }
    assert!(ok > 0);
}

proptest::proptest! {
    #[test]
    fn arbitrary_text_never_panics(s in "\\PC{0,300}") {
        let _ = parse(&s);
    }

    #[test]
    fn arbitrary_cards_never_panic(
        letter in "[RCLVIDEGFHKSQMUXrclvidegfhksqmuxZ.]",
        rest in "[ a-zA-Z0-9=(){}+.*/^,;$-]{0,60}",
    ) {
        let _ = parse(&format!("t\n{letter}{rest}\n"));
    }

    #[test]
    fn simple_netlists_round_trip(
        r in proptest::collection::vec((1u32..9, 1u32..9, 1.0f64..1e6), 1..8),
        v in -100.0f64..100.0,
    ) {
        let mut text = String::from("generated\n");
        text.push_str(&format!("V1 n1 0 DC {v:e}\n"));
        for (i, (a, b, val)) in r.iter().enumerate() {
            text.push_str(&format!("R{} n{a} n{b} {val:e}\n", i + 1));
        }
        text.push_str(".op\n");
        if let Ok(p) = parse(&text) {
            let out = write(&p.netlist).unwrap();
            let q = parse(&out).unwrap();
            proptest::prop_assert_eq!(p.netlist, q.netlist);
        }
    }
}

mod step {
    use super::*;

    const BASE: &str = "divider\nV1 in 0 10\nR1 in out 1k\nR2 out 0 1k\n";

    fn values(card: &str) -> Vec<f64> {
        let p = parse(&format!("{BASE}{card}\n.op\n")).unwrap_or_else(|e| panic!("{card}: {e}"));
        p.netlist.step.expect("a step").values
    }

    fn refused(card: &str) -> String {
        match parse(&format!("{BASE}{card}\n.op\n")) {
            Ok(_) => panic!("`{card}` should be refused"),
            Err(e) => e.to_string(),
        }
    }

    #[test]
    fn the_three_forms_resolve_to_the_values_they_describe() {
        assert_eq!(values(".step R2 list 1k 2.2k 4.7k"), [1e3, 2.2e3, 4.7e3]);
        assert_eq!(values(".step lin R2 1k 3k 1k"), [1e3, 2e3, 3e3]);
        assert_eq!(
            values(".step R2 1k 3k 1k"),
            [1e3, 2e3, 3e3],
            "lin is the default"
        );
        let dec = values(".step dec R2 1k 1meg 1");
        assert_eq!(dec.len(), 4);
        for (got, want) in dec.iter().zip([1e3, 1e4, 1e5, 1e6]) {
            assert!((got - want).abs() <= 1e-9 * want, "{got} vs {want}");
        }
        let oct = values(".step oct R2 1k 4k 1");
        assert_eq!(oct.len(), 3);
        assert!((oct[1] - 2e3).abs() < 1e-6 && (oct[2] - 4e3).abs() < 1e-6);
        assert_eq!(values(".step lin R2 1k 1k 1k"), [1e3]);
    }

    #[test]
    fn the_target_is_matched_without_regard_to_case_and_temp_is_allowed() {
        let p = parse(&format!("{BASE}.step r2 list 1k\n.op\n")).unwrap();
        assert_eq!(p.netlist.step.unwrap().target, "R2");
        assert_eq!(values(".step temp list 0 27 85"), [0.0, 27.0, 85.0]);
    }

    #[test]
    fn a_step_survives_being_written_and_read_again() {
        let p = parse(&format!("{BASE}.step dec R2 1k 100k 2\n.op\n")).unwrap();
        let again = parse(&write(&p.netlist).unwrap()).unwrap();
        let (a, b) = (p.netlist.step.unwrap(), again.netlist.step.unwrap());
        assert_eq!(a.target, b.target);
        assert_eq!(a.values.len(), b.values.len());
        for (x, y) in a.values.iter().zip(&b.values) {
            assert!((x - y).abs() <= 1e-4 * x.abs(), "{x} vs {y}");
        }
    }

    #[test]
    fn a_bad_card_is_refused_with_the_reason() {
        assert!(refused(".step").contains("expected"));
        assert!(refused(".step R2").contains("expected"));
        assert!(refused(".step R2 list").contains("expected"));
        assert!(refused(".step R2 1k 3k").contains("expected"));
        assert!(
            refused(".step R9 list 1k").contains("R9"),
            "an unknown element is named"
        );
        assert!(refused(".step V1x list 1k").to_uppercase().contains("V1X"));
        assert!(refused(".step param R2 list 1k").contains("param"));
        assert!(refused(".step lin R2 3k 1k 1k").contains("below"));
        assert!(refused(".step lin R2 1k 3k 0").contains("positive"));
        assert!(refused(".step dec R2 0 1k 1").contains("above zero"));
        assert!(refused(".step dec R2 1k 1meg 2.5").contains("whole"));
        assert!(refused(".step lin R2 1 1meg 1").contains("1000"));
        assert!(refused(".step R2 list 1k 2k\n.step R1 list 1k").contains("only one"));
    }

    #[test]
    fn a_step_on_something_without_a_single_value_is_refused() {
        let text = "amp\nV1 in 0 1\nR1 in out 1k\nR2 out 0 1k\nE1 x 0 out 0 2\nR3 x 0 1k\n.step E1 list 1 2\n.op\n";
        let e = parse(text).unwrap_err().to_string();
        assert!(e.contains("E1") && e.contains("no single value"), "{e}");
    }

    #[test]
    fn step_inside_a_subckt_is_refused() {
        let e = parse("t\n.subckt S a b\nR1 a b 1k\n.step R1 list 1k\n.ends\n.op\n")
            .unwrap_err()
            .to_string();
        assert!(e.contains("subckt"), "{e}");
    }
}

mod noise {
    use super::*;

    const BASE: &str = "rc\nV1 in 0 DC 0 AC 1\nR1 in out 1k\nC1 out 0 1n\n";

    fn card(card: &str) -> Analysis {
        let p = parse(&format!("{BASE}{card}\n")).unwrap_or_else(|e| panic!("{card}: {e}"));
        p.netlist.analyses.into_iter().next().expect("an analysis")
    }

    fn refused(card: &str) -> String {
        match parse(&format!("{BASE}{card}\n")) {
            Ok(_) => panic!("`{card}` should be refused"),
            Err(e) => e.to_string(),
        }
    }

    #[test]
    fn both_forms_of_the_output_are_read() {
        let a = card(".noise V(out) V1 dec 10 1 1meg");
        let Analysis::Noise {
            output,
            reference,
            source,
            sweep,
            points,
            fstart,
            fstop,
        } = a
        else {
            panic!("not a noise analysis")
        };
        assert_eq!(
            (output.as_str(), reference, source.as_str()),
            ("out", None, "V1")
        );
        assert_eq!((sweep, points, fstart, fstop), (Sweep::Dec, 10, 1.0, 1e6));
        let Analysis::Noise {
            output, reference, ..
        } = card(".noise V(out,in) v1 lin 5 1 100")
        else {
            panic!("not a noise analysis")
        };
        assert_eq!((output.as_str(), reference.as_deref()), ("out", Some("in")));
    }

    #[test]
    fn a_noise_card_survives_being_written_and_read_again() {
        for text in [
            ".noise V(out) V1 dec 10 1 1meg",
            ".noise V(out,in) V1 oct 3 10 10k",
        ] {
            let p = parse(&format!("{BASE}{text}\n")).unwrap();
            let again = parse(&write(&p.netlist).unwrap()).unwrap();
            assert_eq!(p.netlist.analyses, again.netlist.analyses, "{text}");
        }
    }

    #[test]
    fn a_bad_card_is_refused_with_the_reason() {
        assert!(refused(".noise").contains("expected"));
        assert!(refused(".noise V(out) V1 dec 10 1").contains("expected"));
        assert!(refused(".noise I(R1) V1 dec 10 1 1meg").contains("expected"));
        assert!(refused(".noise V(out) V1 log 10 1 1meg").contains("sweep type"));
        assert!(refused(".noise V(out) V1 dec 0 1 1meg").contains("points"));
        assert!(refused(".noise V(out) V1 dec 10 0 1meg").contains("fstart"));
        assert!(refused(".noise V(nowhere) V1 dec 10 1 1meg").contains("nowhere"));
        assert!(refused(".noise V(out) V9 dec 10 1 1meg").contains("V9"));
        assert!(refused(".noise V(out) R1 dec 10 1 1meg")
            .contains("R1 is not a voltage or current source"));
    }
}

mod control_scripts {
    use circuito_core::netlist::Analysis;
    use circuito_spice::parse;

    const BASE: &str = "title\nV1 in 0 DC 1\nR1 in out 1k\nC1 out 0 1u\n";

    #[test]
    fn the_analysis_of_a_control_script_is_taken_and_the_rest_named() {
        let p = parse(&format!(
            "{BASE}.control\nset noaskquit\ntran 10u 5m\nplot v(out)\nprint v(in)\nquit\n.endc\n.end\n"
        ))
        .unwrap();
        assert!(matches!(
            p.netlist.analyses.as_slice(),
            [Analysis::Tran { .. }]
        ));
        let w = p
            .warnings
            .iter()
            .find(|w| w.message.contains(".control script"))
            .expect("a warning names what was not run");
        for name in ["plot", "print", "quit", "set"] {
            assert!(w.message.contains(name), "{}", w.message);
        }
    }

    #[test]
    fn a_script_that_changes_the_circuit_is_refused() {
        for cmd in [
            "alter r1 = 2k",
            "foreach x 1 2 3",
            "reset",
            "source other.cir",
        ] {
            let e = parse(&format!("{BASE}.control\n{cmd}\ntran 1u 1m\n.endc\n"))
                .unwrap_err()
                .to_string();
            assert!(
                e.contains("not supported") && e.contains("refused"),
                "{cmd}: {e}"
            );
        }
    }

    #[test]
    fn an_unclosed_or_stray_control_is_refused() {
        assert!(parse(&format!("{BASE}.control\ntran 1u 1m\n"))
            .unwrap_err()
            .to_string()
            .contains(".endc"));
        assert!(parse(&format!("{BASE}.endc\n"))
            .unwrap_err()
            .to_string()
            .contains(".control"));
    }

    #[test]
    fn csparam_is_ignored_with_a_warning_and_a_cut_pulse_warns() {
        let p = parse(&format!(
            "{BASE}.csparam x=3\nV2 a 0 PULSE(0 1 0 1u 1u 5u 4u)\n.op\n"
        ))
        .unwrap();
        assert!(p.warnings.iter().any(|w| w.message.contains(".csparam")));
        assert!(p.warnings.iter().any(|w| w.message.contains("cut off")));
    }
}

#[test]
fn a_model_of_another_level_is_refused_not_simulated_as_level_one() {
    for model in [
        ".model Q1 NPN LEVEL=4",
        ".model Q1 PNP (LEVEL=8)",
        ".model D1 D LEVEL=3",
        ".model M1 NMOS LEVEL=49",
    ] {
        let e = parse(&format!("t\n{model}\nV1 a 0 1\nR1 a 0 1k\n.op\n"))
            .unwrap_err()
            .to_string();
        assert!(
            e.contains("only level 1") || e.contains("only levels 1 and 3"),
            "{model}: {e}"
        );
    }
    // Level 1, written or implied, is fine.
    parse("t\n.model Q1 NPN LEVEL=1 BF=100\nV1 a 0 1\nR1 a 0 1k\n.op\n").unwrap();
}

mod includes {
    use circuito_spice::{parse, parse_with};
    use std::collections::HashMap;

    fn files(list: &[(&str, &str)]) -> HashMap<String, String> {
        list.iter()
            .map(|(n, t)| (n.to_string(), t.to_string()))
            .collect()
    }

    fn run(
        text: &str,
        fs: &HashMap<String, String>,
    ) -> Result<circuito_spice::Parsed, circuito_spice::ParseError> {
        parse_with(text, &mut |name, _from| {
            fs.get(name)
                .cloned()
                .ok_or_else(|| format!("no file `{name}`"))
        })
    }

    #[test]
    fn an_included_model_is_used_and_the_end_of_the_file_is_not_the_end() {
        let fs = files(&[("d.mod", ".model DX D(IS=1e-12)\n.end\n")]);
        let p = run(
            "t\n.include \"d.mod\"\nV1 a 0 1\nR1 a b 1k\nD1 b 0 DX\n.op\n.end\n",
            &fs,
        )
        .unwrap();
        assert_eq!(p.netlist.models.len(), 1);
        assert_eq!(p.netlist.analyses.len(), 1);
        // Without a loader the card is still refused.
        assert!(parse("t\n.include d.mod\n.op\n").is_err());
    }

    #[test]
    fn a_lib_section_takes_only_its_own_lines() {
        let fs = files(&[(
            "l.lib",
            ".lib fast\n.model DX D(IS=1e-12)\n.endl\n.lib slow\n.model DX D(IS=1e-9)\n.endl\n",
        )]);
        let p = run("t\n.lib l.lib slow\nV1 a 0 1\nD1 a 0 DX\n.op\n", &fs).unwrap();
        let is = p
            .netlist
            .models
            .values()
            .next()
            .unwrap()
            .params
            .get("IS")
            .copied()
            .unwrap();
        assert!((is - 1e-9).abs() < 1e-21, "{is}");
        let e = run("t\n.lib l.lib nope\n.op\n", &fs)
            .unwrap_err()
            .to_string();
        assert!(e.contains("nope") && e.contains("section"), "{e}");
    }

    #[test]
    fn an_error_inside_an_included_file_names_the_file_and_its_line() {
        let fs = files(&[("bad.inc", "* comment\nR1 a b notanumber\n")]);
        let e = run("t\nV1 a 0 1\n.include bad.inc\n.op\n", &fs).unwrap_err();
        assert_eq!(e.line, 2, "{e}");
        assert!(e.to_string().contains("bad.inc"), "{e}");
    }

    #[test]
    fn a_file_that_includes_itself_stops_at_the_depth_limit() {
        let fs = files(&[("loop.inc", ".include loop.inc\n")]);
        let e = run("t\n.include loop.inc\n.op\n", &fs)
            .unwrap_err()
            .to_string();
        assert!(e.contains("nested"), "{e}");
    }

    #[test]
    fn a_file_the_loader_refuses_is_an_error_on_the_card() {
        let e = run("t\nV1 a 0 1\n.include nothere.inc\n.op\n", &files(&[])).unwrap_err();
        assert_eq!(e.line, 3);
        assert!(e.to_string().contains("nothere.inc"), "{e}");
    }
}

#[test]
fn a_global_node_is_shared_by_every_instance_and_round_trips() {
    let text = "t\n.global vdd\n.subckt LOAD out\nR1 vdd out 1k\nR2 out 0 1k\n.ends\n\
                V1 vdd 0 4\nX1 a LOAD\nX2 b LOAD\n.op\n";
    let p = parse(text).unwrap();
    assert_eq!(p.netlist.globals, vec!["vdd".to_string()]);
    let flat = p.netlist.flatten().unwrap();
    // One `vdd`, no private `X1.vdd` or `X2.vdd`.
    let names: Vec<&str> = flat.nodes.names().collect();
    assert!(names.contains(&"vdd"), "{names:?}");
    assert!(!names.iter().any(|n| n.ends_with(".vdd")), "{names:?}");
    // Without `.global` each instance gets a private floating node.
    let plain = parse(&text.replace(".global vdd\n", ""))
        .unwrap()
        .netlist
        .flatten()
        .unwrap();
    assert!(plain.nodes.names().any(|n| n.ends_with(".vdd")));
    let again = parse(&write(&p.netlist).unwrap()).unwrap();
    assert_eq!(again.netlist.globals, p.netlist.globals);
    assert!(parse("t\n.global\n.op\n").is_err());
}

mod scopes {
    use super::*;

    #[test]
    fn a_model_inside_a_subckt_is_global_like_ngspice() {
        let p = parse("t\n.subckt CLAMP a b\n.model DX D(IS=1e-12)\nD1 a b DX\n.ends\nV1 n 0 1\nR1 n m 1k\nX1 m 0 CLAMP\n.op\n")
            .unwrap();
        assert!(p.netlist.models.contains_key("DX"));
        p.netlist.flatten().unwrap().validate().unwrap();
    }

    #[test]
    fn the_same_model_card_in_a_parametrised_subckt_is_read_once_per_use_not_twice() {
        let text = "t\n.subckt LOAD a b params: r=1k\n.model DX D(IS=1e-12)\nR1 a b {r}\nD1 b 0 DX\n.ends\n\
                    V1 n 0 1\nX1 n x LOAD r=1k\nX2 n y LOAD r=2k\n.op\n";
        let p = parse(text).unwrap();
        assert_eq!(p.netlist.models.len(), 1);
        assert_eq!(p.netlist.subckts.len(), 2);
    }

    /// As in ngspice, a `.subckt`'s own model wins inside it and leaves the outer one alone,
    /// whichever of the two comes first in the file.
    #[test]
    fn a_model_given_again_with_other_values_in_a_subckt_is_local_to_it() {
        let outer = ".model DX D(IS=1e-12)\n";
        let inner = ".subckt S a b\n.model DX D(IS=2e-12)\nD1 a b DX\n.ends\n";
        for text in [
            format!("t\n{outer}{inner}V1 n 0 1\nX1 n 0 S\nD2 n 0 DX\n.op\n"),
            format!("t\n{inner}{outer}V1 n 0 1\nX1 n 0 S\nD2 n 0 DX\n.op\n"),
        ] {
            let p = parse(&text).unwrap();
            let flat = p.netlist.flatten().unwrap();
            let is = |element: &str| match flat.element(element) {
                Some(Element::Diode { model, .. }) => p.netlist.models[model].params["IS"],
                other => panic!("{element}: {other:?}"),
            };
            assert_eq!(is("D1.X1"), 2e-12);
            assert_eq!(is("D2"), 1e-12);
        }
    }

    #[test]
    fn a_param_inside_a_subckt_is_local_to_it() {
        let text = "t\n.param k=2\n.subckt S a b\n.param k=5\nR1 a b {k*1k}\n.ends\nR2 n 0 {k*1k}\nX1 n m S\nV1 n 0 1\n.op\n";
        let p = parse(text).unwrap();
        let flat = p.netlist.flatten().unwrap();
        let value = |name: &str| match flat.element(name) {
            Some(Element::Resistor { value, .. }) => *value,
            other => panic!("{name}: {other:?}"),
        };
        assert_eq!(value("R2"), 2000.0);
        assert_eq!(value("R1.X1"), 5000.0);
        // The global parameter is not changed by the subcircuit.
        assert_eq!(p.netlist.params, vec![("K".to_string(), 2.0)]);
    }

    #[test]
    fn a_param_inside_a_parametrised_subckt_sees_the_parameters_and_stays_inside() {
        let text = "t\n.subckt DIV a b params: r=1k\n.param r2={r*3}\nR1 a b {r2}\n.ends\n\
                    V1 n 0 1\nX1 n 0 DIV r=1k\nX2 n 0 DIV r=2k\nR3 n 0 {r2}\n.op\n";
        // `r2` exists only inside the subcircuit, so the top-level use is an error.
        assert!(parse(text).is_err());
        let ok = parse(&text.replace("R3 n 0 {r2}\n", "")).unwrap();
        let flat = ok.netlist.flatten().unwrap();
        let mut values: Vec<f64> = flat
            .elements
            .iter()
            .filter_map(|e| match e {
                Element::Resistor { value, .. } => Some(*value),
                _ => None,
            })
            .collect();
        values.sort_by(f64::total_cmp);
        assert_eq!(values, vec![3000.0, 6000.0]);
    }

    #[test]
    fn a_two_source_dc_card_is_an_inner_sweep_with_the_second_source_as_the_step() {
        let p =
            parse("t\nV1 a 0 0\nV2 b 0 0\nR1 a o 1k\nR2 b o 1k\n.dc V1 0 4 2 V2 1 3 1\n").unwrap();
        assert!(matches!(&p.netlist.analyses[..], [Analysis::Dc { source, .. }] if source == "V1"));
        let step = p.netlist.step.as_ref().unwrap();
        assert_eq!(step.target, "V2");
        assert_eq!(step.values, vec![1.0, 2.0, 3.0]);
        // A descending outer sweep keeps its direction.
        let q =
            parse("t\nV1 a 0 0\nV2 b 0 0\nR1 a o 1k\nR2 b o 1k\n.dc V1 0 4 2 V2 3 1 1\n").unwrap();
        assert_eq!(q.netlist.step.as_ref().unwrap().values, vec![3.0, 2.0, 1.0]);
        // It cannot also have a .step card.
        let e = parse("t\nV1 a 0 0\nV2 b 0 0\nR1 a o 1k\nR2 b o 1k\n.step R1 list 1k 2k\n.dc V1 0 4 2 V2 1 3 1\n")
            .unwrap_err()
            .to_string();
        assert!(e.contains(".step"), "{e}");
    }
}

#[test]
fn a_single_quoted_expression_means_the_braced_one_and_method_gear_is_named_not_obeyed() {
    let p = parse("t\n.param vcc=5\nV1 a 0 'vcc/2'\nR1 a b '2*1k'\n.options method=gear\n.op\n")
        .unwrap();
    assert!(
        p.warnings.iter().any(|w| w.message.contains("GEAR")),
        "{:?}",
        p.warnings
    );
    let flat = p.netlist.flatten().unwrap();
    match flat.element("R1") {
        Some(Element::Resistor { value, .. }) => assert_eq!(*value, 2000.0),
        other => panic!("{other:?}"),
    }
    let q = parse("t\n.param w='1u*3'\nR1 a 0 {w*1e6}\n.op\n").unwrap();
    assert_eq!(q.netlist.params, vec![("W".to_string(), 3e-6)]);
}

#[test]
fn a_bsim_model_is_refused_for_its_level_not_for_its_version_string() {
    let e = fail("t\n.model N1 NMOS (LEVEL=14 VERSION=4.3.0 TNOM=27)\n.op\n");
    assert!(
        e.contains("levels 1 and 3") && e.contains("LEVEL=14"),
        "{e}"
    );
}

/// A script that only picks ngspice's matrix solver changes nothing here; one that sets a
/// tolerance does, and stays refused.
#[test]
fn a_control_script_may_pick_the_matrix_solver() {
    let text = "t\nV1 a 0 1\nR1 a 0 1k\n.control\noption sparse ; KLU will fail\nop\n.endc\n";
    assert_eq!(parse(text).unwrap().netlist.analyses.len(), 1);
    let e = parse("t\nV1 a 0 1\nR1 a 0 1k\n.control\noption reltol=0.1\nop\n.endc\n").unwrap_err();
    assert!(e.message.contains("option"), "{}", e.message);
}

/// Scripts that run the circuit only when not in batch mode (`if $?batchmode ... else run ...
/// end`) are common in ngspice example files. Circuito is batch mode, so the first branch is the
/// one that counts.
#[test]
fn a_control_script_that_asks_for_batch_mode_takes_that_branch() {
    let base = "t\nV1 a 0 1\nR1 a 0 1k\n.tran 1u 1m\n";
    let text = format!(
        "{base}.control\nif $?batchmode\nelse\n  run\n  foreach v a\n    alter R1 = 2k\n  end\n  plot v(a)\nend\n.endc\n"
    );
    assert_eq!(parse(&text).unwrap().netlist.analyses.len(), 1);
    // What runs in batch mode is read like any other command, and a change to the circuit there
    // is still refused.
    let text = format!("{base}.control\nif $?batchmode\nalter R1 = 2k\nend\n.endc\n");
    assert!(parse(&text).unwrap_err().to_string().contains("alter"));
    // Any other condition is refused, and so is one that is never closed.
    let text = format!("{base}.control\nif x > 1\nend\n.endc\n");
    assert!(parse(&text).unwrap_err().to_string().contains("`if`"));
    let text = format!("{base}.control\nif $?batchmode\nelse\nrun\n.endc\n");
    assert!(parse(&text)
        .unwrap_err()
        .to_string()
        .contains("never closed"));
}
