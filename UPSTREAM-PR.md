# Upstream drafts (for the owner; not part of the change)

This file holds the text for an upstream pull request and a separate upstream issue. Drop it
from the branch before the change goes upstream. Per upstream's AGENTS.md, pull requests go to
tangency-labs/solidcraft (solidcore lives there at `solidcore/`); tangency-labs/solidcore is a
mirror.

Branch base: tangency-labs/solidcore `main` at `d9dcf6f726eeeecab18cca639ea7bd96714418d4`
(Merge #26445).

---

## Pull request

**Title:** solidcore-ops: `Body::from_record_healed` builds an untrusted record's healed body without its record order

**Body:**

Importers that build a body from an untrusted record, such as a STEP solid from
`solidcore-step`'s topology reader, call `Body::from_record(record, false)`. When the kernel's
healer changes the record's topology (it removes an edge shorter than its tolerance, merges
vertices or drops a sliver face), the conversion no longer knows which kernel entity each
record index names. So `to_kernel`, `to_kernel_unchecked` and `to_kernel_with_bare_uses` refuse
the record with `Unsupported::NotYet("the healer changed the record's topology, so its record
order is not known")`, and `from_record` gives that refusal as `Error::Unsupported`.

An importer never names entities by record index, so it doesn't need the order.
`solidcore_convert::brep::to_kernel_body` already returns the healed body without one, but
solidcore-ops had no API for it, so a solidcore-ops caller couldn't get the body. In one
application's test set of 159 STEP files, 35 are refused for this reason alone.

What changes:

- `solidcore-ops`: new `Body::from_record_healed(record: &Record) -> Result<Body>`. It builds
  the record untrusted (with the healer) through `to_kernel_body`, inside `run(...)` like
  `from_record`, so it gets the same session handling (a panic comes back as
  `Error::Internal`; failure callback; failure codes) and the same mapping of refusals
  (`Error::Record` for a record that fails validation, `Error::Unsupported` for what the
  conversion doesn't carry yet, the kernel's own errors by their type). Its only difference
  from `from_record` is that it doesn't refuse a record the healer changed. It returns the
  body without an `Order`.
- `solidcore-step` is unchanged. Its import path returns records (`read_solids`,
  `read_solids_with`) and never builds a `Body`; the caller does. Its one internal build (the
  shell volume sign in `kernel.rs`) already calls `to_kernel_body`. Callers that only need the
  body switch from `Body::from_record(&solid.brep, false)` to
  `Body::from_record_healed(&solid.brep)`.

Tests (`crates/solidcore-ops/tests/from_record_healed.rs`, in the `ops` test binary):

- `a_record_the_healer_changes_is_refused_with_an_order_and_built_healed_without_one`: the
  2 mm box's record with one edge split 1e-8 mm from its end (13 edges, 9 vertices; the short
  edge is far below its tolerance). Trusted, `from_record` builds it as it is (13 edges, total
  order). Untrusted, `from_record` refuses it with `Error::Unsupported` naming the healer.
  `from_record_healed` builds it with 6 faces, 12 edges and 8 vertices (the healer removed the
  short edge and its vertex). The result passes `check(CheckLevel::All)` with no failures, its
  volume is 8 within 1e-9 relative, and it goes back to a record with its own total order.
- `a_record_the_healer_leaves_alone_builds_the_same_body_healed_or_with_its_order`: the plain
  box record gives the same counts and the same record back through either API, with volume 8.
- `a_record_that_fails_its_validation_is_refused_healed_too`: a record whose edge names a
  vertex that doesn't exist is refused with `Error::Record`, not built.

Verification (under `nice -n 10`): `cargo fmt --all --check`, `cargo clippy --workspace
--all-targets -- -D warnings`, `cargo test -p solidcore-ops --test ops from_record_healed`,
`cargo test -p solidcore-convert`, `cargo test -p solidcore`, `cargo check -p solidcore
--target wasm32-unknown-unknown`. No kernel code changes, so no goldens move.

---

## Issue

**Title:** solidcore has no exact pcurve for a spline edge on a spline surface; STEP files that omit those pcurves are refused

**Body:**

STEP files often give an `EDGE_CURVE` on a B-spline surface as a 3D B-spline curve with no
`PCURVE` / `SURFACE_CURVE` for that face (the 3D curve is the only geometry the producer
writes). solidcore's record needs a pcurve for every use of an edge on a face. For a use with
no closed form (a spline edge on a spline surface has none), `solidcore-step`'s
`read_solids` refuses the solid ("A face's use with no closed-form pcurve refuses its
solid"). `read_solids_with(ex, trims)` hands those uses to a caller-supplied
`solidcore_ops::pcurve::Trims`, so every application has to make its own.

Today an application traces these pcurves itself (projecting the 3D curve onto the surface and
fitting a 2D B-spline), outside the kernel. That puts geometry in the application layer, which
upstream's layer rules keep in `solidcore`. Each application's fit tolerance and failure
behaviour also differ.

Latest `main` adds `Body::from_record_bare(record, trusted, bare)` (and
`solidcore_convert::brep::to_kernel_with_bare_uses`): uses named in `bare` go to the kernel
without a record pcurve, and the kernel makes their trims the way it makes every trim it
needs. The STEP reader doesn't use it yet: its import path still requires a pcurve on every
use before the record exists, so a file that omits these pcurves is refused, or depends on the
caller's `Trims`, before `from_record_bare` could help.

What's needed:

1. A kernel construction for a spline edge's pcurve on a spline surface (projection of the 3D
   curve onto the surface, with the trim certified against the edge's tolerance), owned by
   `solidcore`, so no application traces it.
2. `solidcore-step` either makes these pcurves through (1), or leaves them out of the record
   and reports them as bare uses (`(face, loop, position)`, sorted) so the caller builds with
   `Body::from_record_bare`. A combined healed + bare entry point (no record order, bare uses
   allowed) would serve importers, which need neither the order nor record pcurves.

Reproduction: any STEP AP203/AP214 file whose `ADVANCED_FACE` on a `B_SPLINE_SURFACE_WITH_KNOTS`
is bounded by `EDGE_CURVE`s on `B_SPLINE_CURVE_WITH_KNOTS` with no `PCURVE` for that face.
`solidcore_step::read_solids` lists the solid in `Solids::failures`.
