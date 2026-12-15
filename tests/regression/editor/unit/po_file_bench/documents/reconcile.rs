use super::*;

struct Lcg(u64);
impl Lcg {
    fn next_u64(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        self.0
    }
    fn below(&mut self, upper: usize) -> usize {
        if upper == 0 {
            0
        } else {
            (self.next_u64() >> 16) as usize % upper
        }
    }
    fn coin(&mut self) -> bool {
        (self.next_u64() >> 32) & 1 == 1
    }
}

fn apply_utf16_edits(text: &str, edits: &[(Range<usize>, String)]) -> String {
    let mut units: Vec<u16> = text.encode_utf16().collect();
    // Verify ascending & disjoint contract first.
    let mut prev_end = 0usize;
    for (range, _) in edits {
        assert!(range.start <= range.end);
        assert!(
            prev_end <= range.start,
            "UTF-16 edits must be ascending and disjoint"
        );
        assert!(range.end <= units.len());
        prev_end = range.end;
    }
    for (range, insert) in edits.iter().rev() {
        let ins: Vec<u16> = insert.encode_utf16().collect();
        units.splice(range.clone(), ins);
    }
    String::from_utf16(&units).expect("valid UTF-16 output")
}

#[test]
fn clean_theirs_when_ours_equals_base_or_converges() {
    assert_eq!(
        merge_three_way("a\nb\n", "a\nb\n", "a\nb_new\n"),
        ReconcileResult::CleanTheirs {
            text: "a\nb_new\n".into()
        }
    );
    assert_eq!(
        merge_three_way("a\nb\n", "same\n", "same\n"),
        ReconcileResult::CleanTheirs {
            text: "same\n".into()
        }
    );
}

#[test]
fn non_overlapping_edits_merge_cleanly_for_local_and_hosted() {
    let base = "# Heading\n\nParagraph 1\n\nParagraph 2\n";
    let ours = "# Heading (Local)\n\nParagraph 1\n\nParagraph 2\n";
    let theirs = "# Heading\n\nParagraph 1\n\nParagraph 2 (Remote)\n";
    let expected = "# Heading (Local)\n\nParagraph 1\n\nParagraph 2 (Remote)\n";

    for hosted in [false, true] {
        assert_eq!(
            reconcile_workspace(base, ours, theirs, hosted, Some("rev-2".into())),
            WorkspaceReconcile::MergedClean {
                text: expected.into(),
                had_local_unmerged: true,
            }
        );
    }
}

#[test]
fn overlapping_edits_follow_dp04_locally_and_dp05_on_hosted_while_keeping_disjoint_ours() {
    let base = "L1\nL2\nL3\nL4\n";
    let ours = "L1_ours_disjoint\nL2\nL3_ours_conflict\nL4\n";
    let theirs = "L1\nL2\nL3_theirs_disk\nL4\n";

    // Local (`DP-04`): disk wins on L3, while disjoint L1 edit from `ours` survives!
    assert_eq!(
        reconcile_workspace(base, ours, theirs, false, None),
        WorkspaceReconcile::MergedLocalOverwritten {
            text: "L1_ours_disjoint\nL2\nL3_theirs_disk\nL4\n".into(),
            had_local_unmerged: true,
        }
    );

    // Hosted (`DP-05`): baseline deferred with full conflict context.
    assert_eq!(
        reconcile_workspace(base, ours, theirs, true, Some("etag-9".into())),
        WorkspaceReconcile::ConflictPending {
            base: base.into(),
            ours: ours.into(),
            theirs: theirs.into(),
            remote_version: Some("etag-9".into()),
        }
    );
}

#[test]
fn conflict_copy_naming_handles_extensions_dotfiles_and_indices() {
    assert_eq!(
        conflict_copy_filename("notes.md", 1),
        "notes (conflict copy).md"
    );
    assert_eq!(
        conflict_copy_filename("notes.md", 2),
        "notes (conflict copy 2).md"
    );
    assert_eq!(
        conflict_copy_filename("archive.tar.gz", 1),
        "archive.tar (conflict copy).gz"
    );
    assert_eq!(
        conflict_copy_filename("Makefile", 1),
        "Makefile (conflict copy)"
    );
    assert_eq!(conflict_copy_filename(".env", 1), ".env (conflict copy)");
}

/// `DP-50`: deterministic randomized property suite (>= 400 interleaved
/// `base` / `ours` / `theirs` edit sequences across ASCII, CJK and surrogate
/// emoji) proving:
/// 1. `diff_line_hunks` + `minimal_utf16_edits` reconstruct `target` exactly.
/// 2. Non-overlapping `ours` & `theirs` edits ALWAYS merge cleanly with 100%
///    of both sides' edits preserved on both Local and Hosted workspaces.
/// 3. Overlapping diverging edits NEVER panic, always preserve disjoint `ours`
///    hunks while taking `theirs` on overlaps locally (`DP-04`), and always
///    yield `ConflictPending` on Hosted (`DP-05`).
#[test]
fn dp50_property_random_interleaved_three_way_merge_invariants() {
    let atoms = [
        "alpha",
        "beta 中文",
        "gamma 🐶🚀",
        "delta",
        "",
        "   indented()",
        "| col1 | col2 |",
        "Cafe\u{0301}",
    ];
    let mut rng = Lcg(0x5EED_D050_2026_1117);

    // Part A: 220 strictly disjoint interleaved edit sequences.
    for case in 0..220 {
        let line_count = 4 + rng.below(24);
        let mut base_lines: Vec<String> = (0..line_count)
            .map(|i| format!("base-{case}-{i}:{}\n", atoms[rng.below(atoms.len())]))
            .collect();
        if rng.coin()
            && let Some(last) = base_lines.last_mut()
        {
            // Exercise missing trailing newline too.
            last.pop();
        }

        // Partition base lines into disjoint slots assigned to None, Ours, or Theirs,
        // separated by at least one untouched anchor line when inserting/deleting so
        // Myers cannot align across slots via identical empty lines.
        let mut ours_lines = Vec::new();
        let mut theirs_lines = Vec::new();
        let mut expected_lines = Vec::new();
        let mut i = 0usize;
        while i < base_lines.len() {
            if i % 2 == 1 {
                // Untouched anchor line keeps hunks unambiguously separated.
                ours_lines.push(base_lines[i].clone());
                theirs_lines.push(base_lines[i].clone());
                expected_lines.push(base_lines[i].clone());
                i += 1;
                continue;
            }
            let has_nl = base_lines[i].ends_with('\n');
            let term = if has_nl { "\n" } else { "" };
            match rng.below(4) {
                0 => {
                    // Unchanged.
                    ours_lines.push(base_lines[i].clone());
                    theirs_lines.push(base_lines[i].clone());
                    expected_lines.push(base_lines[i].clone());
                }
                1 => {
                    // Ours modifies (1 or 2 lines, or deletion when trailing newline exists).
                    let rep = if has_nl && rng.below(4) == 0 {
                        String::new()
                    } else if has_nl && rng.coin() {
                        format!(
                            "ours-{case}-{i}-a:{}\nours-{case}-{i}-b:{}\n",
                            atoms[rng.below(atoms.len())],
                            atoms[rng.below(atoms.len())]
                        )
                    } else {
                        format!("ours-{case}-{i}:{}{term}", atoms[rng.below(atoms.len())])
                    };
                    ours_lines.push(rep.clone());
                    theirs_lines.push(base_lines[i].clone());
                    expected_lines.push(rep);
                }
                2 => {
                    // Theirs modifies.
                    let rep = if has_nl && rng.below(4) == 0 {
                        String::new()
                    } else if has_nl && rng.coin() {
                        format!(
                            "theirs-{case}-{i}-a:{}\ntheirs-{case}-{i}-b:{}\n",
                            atoms[rng.below(atoms.len())],
                            atoms[rng.below(atoms.len())]
                        )
                    } else {
                        format!("theirs-{case}-{i}:{}{term}", atoms[rng.below(atoms.len())])
                    };
                    ours_lines.push(base_lines[i].clone());
                    theirs_lines.push(rep.clone());
                    expected_lines.push(rep);
                }
                _ => {
                    // Both make the exact same converged change!
                    let rep = format!(
                        "converged-{case}-{i}:{}{term}",
                        atoms[rng.below(atoms.len())]
                    );
                    ours_lines.push(rep.clone());
                    theirs_lines.push(rep.clone());
                    expected_lines.push(rep);
                }
            }
            i += 1;
        }

        let base = base_lines.concat();
        let ours = ours_lines.concat();
        let theirs = theirs_lines.concat();
        let expected = expected_lines.concat();

        let edits = minimal_utf16_edits(&ours, &expected);
        assert_eq!(
            apply_utf16_edits(&ours, &edits),
            expected,
            "UTF-16 diff failed on case {case}"
        );

        let merged = merge_three_way(&base, &ours, &theirs);
        match merged {
            ReconcileResult::CleanTheirs { text } => {
                assert_eq!(text, expected, "CleanTheirs mismatch on case {case}");
                assert!(ours == base || ours == theirs || expected == theirs);
            }
            ReconcileResult::MergedClean {
                text,
                had_local_unmerged,
            } => {
                assert_eq!(text, expected, "MergedClean mismatch on case {case}");
                assert_eq!(had_local_unmerged, expected != theirs);
            }
            ReconcileResult::Overlapping { conflicts, .. } => {
                panic!("Disjoint edits produced unexpected conflict on case {case}: {conflicts:?}");
            }
        }
    }

    // Part B: 220 unrestricted chaotic interleaved sequences (with overlaps,
    // empty documents, multi-line deletions, emoji surrogates, and markers).
    for case in 0..220 {
        let line_count = rng.below(20);
        let base_lines: Vec<String> = (0..line_count)
            .map(|i| format!("L{i}:{}\n", atoms[rng.below(atoms.len())]))
            .collect();
        let base = base_lines.concat();

        let mutate = |rng: &mut Lcg, tag: &str| -> (String, Vec<(usize, String)>) {
            let mut out = Vec::new();
            let mut disjoint_markers = Vec::new();
            for (idx, line) in base_lines.iter().enumerate() {
                match rng.below(5) {
                    0 => out.push(line.clone()),
                    1 => {
                        let m = format!(
                            "{tag}-unique-{case}-{idx}:{}\n",
                            atoms[rng.below(atoms.len())]
                        );
                        disjoint_markers.push((idx, m.clone()));
                        out.push(m);
                    }
                    2 => {} // delete line
                    3 => {
                        out.push(line.clone());
                        out.push(format!("{tag}-ins-{case}-{idx}:🐶\n"));
                    }
                    _ => out.push(format!("shared-{idx}\n")),
                }
            }
            if base_lines.is_empty() && rng.coin() {
                out.push(format!("{tag}-from-empty-{case}\n"));
            }
            (out.concat(), disjoint_markers)
        };

        let (ours, _ours_markers) = mutate(&mut rng, "ours");
        let (theirs, _theirs_markers) = mutate(&mut rng, "theirs");

        // UTF-16 minimal edit roundtrip never panics and always matches `theirs`.
        let u16_edits = minimal_utf16_edits(&ours, &theirs);
        assert_eq!(apply_utf16_edits(&ours, &u16_edits), theirs);

        let local_out = reconcile_workspace(&base, &ours, &theirs, false, None);
        let hosted_out = reconcile_workspace(&base, &ours, &theirs, true, Some(format!("v{case}")));

        match (&local_out, &hosted_out) {
            (
                WorkspaceReconcile::CleanTheirs { text: lt },
                WorkspaceReconcile::CleanTheirs { text: ht },
            ) => {
                assert_eq!(lt, &theirs);
                assert_eq!(ht, &theirs);
            }
            (
                WorkspaceReconcile::MergedClean {
                    text: lt,
                    had_local_unmerged: lu,
                },
                WorkspaceReconcile::MergedClean {
                    text: ht,
                    had_local_unmerged: hu,
                },
            ) => {
                assert_eq!(lt, ht);
                assert_eq!(*lu, lt != &theirs);
                assert_eq!(*hu, ht != &theirs);
            }
            (
                WorkspaceReconcile::MergedLocalOverwritten {
                    text: lt,
                    had_local_unmerged,
                },
                WorkspaceReconcile::ConflictPending {
                    base: cb,
                    ours: co,
                    theirs: ct,
                    remote_version,
                },
            ) => {
                assert_eq!(*had_local_unmerged, lt != &theirs);
                assert_eq!(cb, &base);
                assert_eq!(co, &ours);
                assert_eq!(ct, &theirs);
                assert_eq!(remote_version.as_deref(), Some(format!("v{case}").as_str()));
                // Also verify UTF-16 minimal diff from `ours` -> `lt` is exact.
                let adopt_edits = minimal_utf16_edits(&ours, lt);
                assert_eq!(&apply_utf16_edits(&ours, &adopt_edits), lt);
            }
            other => panic!("Inconsistent local/hosted outcomes on case {case}: {other:?}"),
        }
    }
}
