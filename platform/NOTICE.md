# Platform code provenance and licensing status

The initial ZyrOS platform contracts were adapted with the project owner's authorization from the supplied RHELMA source snapshot:

- RHELMA branch: `p2-implementation`
- Source HEAD recorded by the supplied review bundle: `14ccc4501752f67cc37908177de32c9e413c1fe2`
- Bundle: `rhelma-review-bundle-20260914T065623Z.tar.gz`
- The supplied worktree patch only reformatted `apps/event-outbox-relay/tests/relay_postgres_test.rs`; it did not affect the platform crates adapted here.

Source areas used:

- `crates/rhelma-capabilities`
- `crates/rhelma-node-protocol`
- `crates/rhelma-native-intelligence`
- `apps/ai-orchestrator/src/orchestrator/router.rs`

The code in this workspace has been renamed, narrowed, and/or modified for ZyrOS. The project owner has explicitly authorized reuse and modification of their RHELMA code for ZyrOS. The ZyrOS repository and these crates remain marked `UNLICENSED` until the owner chooses and publishes a licensing policy. Do not infer an MIT, Apache-2.0, or Elastic License grant for this ZyrOS workspace from the source repository's mixed metadata.

Third-party dependencies retain their own upstream licenses. This notice does not relicense those dependencies.
