# Bench results

`cargo run -p vox-app -- --bench` writes its report to `bench/`, which git
ignores (it also holds the benchmark's own world). A report worth keeping —
a milestone's baseline, a before/after pair — is copied here and committed,
with a line below saying what it is.

The benchmark runs in its own world, `bench/world-v<generator version>`,
created from the default seed on first use. It never touches `world/`.

| File | What it shows | Commit |
|---|---|---|
| `2026-11-audit-cloud-before.md` | The audit's "before": `main` at the M15 catalogue merge. **Cloud container, software GPU (llvmpipe), 4 cores, ~5 fps** — the frame is rasteriser-bound, so only the streaming columns (settle, relight, mesh, worst frame) mean anything, and only against its pair | `cbef977` |
| `2026-11-audit-cloud-after.md` | The same run after the audit's engine changes (before the relight CPU columns were added to the report) | `3b9d347` |
| `2026-12-m16-task4-cloud-before.md` | M16 task 4's "before": generator version 25 with the geology unread (task 3). Cloud container, llvmpipe, as above | `1d244de` |
| `2026-12-m16-task4-cloud-after.md` | The same run with rock in the chunks (version 26). Settle 21–48 s (23–46), relit 237–405 chunks/s (255–415), meshed 157–273/s (173–262), relight 50–133 µs a chunk (52–132; land at 6 levels 90, from 69), mesh 2–101 µs (3–112), triangles and GPU memory the same: within this machine's run-to-run noise. The owner's bench is the one that counts | task 4 |

| `bench-1796686197.md` | **M15's close** (2026-12-07): generator version 25, same machine and build profile as the baseline below. Its starts are on different ground (the tectonic terrain moved the land), so it is not like-for-like. Frame rate 12–19% under the baseline in most phases, 24–31% on rivers and the waterfall — a near-fixed ~0.15–0.3 ms a frame (0.5–0.6 where water fills the view), the water-depth pass added since (`31ddc7d`), plus 12–33% more triangles (cliffs, canyons, mesas); 1% low on land unchanged (73–77), ocean 65–67 (74–77). Per chunk: land mesh 165 µs (193), relight 145–149 (193); ocean mesh 212 (180), relight 214 (180). Sprint ends with a backlog of 364–386, mostly ready to mesh (0–119) | `fe712ff` |
| `bench-1794373242.md` | **M15's baseline** (2026-11-11): generator version 8 on the audited build, with the tectonic framework built but unread. The owner's RTX 4060, 800×600, dev build. Against `bench-1793567649.md` below: sprint 786–866 fps (was 654–730), 1% low 72–77 (58–66), relight 76–95 ms/s (157–196), backlog at the end of a sprint 0 (219–246; one phase 119), mesh 180–194 µs per chunk (202–213); worst sprint frame unchanged at 31–46 ms | `bed24e6` |
| `bench-1793567649.md` | The last M14 bench before the audit (2026-11-01, generator version 4): the "before" for the row above | — |
| other `bench-*.md` | The owner's raw reports from M12–M14, named by Unix time; what each showed is in that milestone's spec | — |

Criterion 9 of M15 ("within ~10% of M14's version-8 re-bench") compares
against `bench-1794373242.md`.
