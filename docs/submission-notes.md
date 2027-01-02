# Submission Notes — GDG on Campus IPB University

**Team:** DPR  
**Product:** AegisPC  
**Current desktop release:** v1.5.1  
**Preliminary deadline:** 6 January 2027, 23:59 WIB

## Final status

AegisPC v1.5.1 is the current public desktop release. It keeps the v1.2.0 cloud gate (`minimum client version 1.2.0`) and ships the v1.5.0 ecosystem plus the Cloud Remote telemetry sync hotfix.

| Item | Link |
| :--- | :--- |
| Source | [https://github.com/Shiki-12/Aegis-pc](https://github.com/Shiki-12/Aegis-pc) |
| Desktop release | [https://github.com/Shiki-12/Aegis-pc/releases/tag/v1.5.1](https://github.com/Shiki-12/Aegis-pc/releases/tag/v1.5.1) |
| Public portal | [https://aegispc.web.id](https://aegispc.web.id) |
| Cloud API | [https://api.aegispc.web.id/health](https://api.aegispc.web.id/health) |

## Quality metrics from the current tree

| Check | Result |
| :--- | :--- |
| Desktop Rust tests | **104** passed (`cargo test --manifest-path src-tauri/Cargo.toml`) |
| Cloud Rust tests | **51** passed (`cargo test --manifest-path aegis-cloud/Cargo.toml`) |
| i18n keys | **907** English and **907** Indonesian, `0` leaks (`node scripts/verify-i18n.mjs`) |

The cloud package version remains `1.2.0`. That is intentional: v1.5.1 is a desktop and companion hotfix and does not raise `MIN_REQUIRED_CLIENT_VERSION` or change `aegis-cloud`.

## AI tooling transparency log

This log is written so the originality statement can describe tool use honestly.

- The team defined the product problem, the HITL safety boundary, the competition scope, and the release decisions.
- An AI coding assistant was used to help draft code, tests, release steps, and documentation under those decisions.
- Architecture choices that stayed under team control include: Rust-enforced approval tokens, no silent Tier-2 execution, server-managed provider keys, desktop attestation, zero-knowledge Cloud Remote, and the decision not to reset the cloud database or rotate the client secret for the v1.5.0 release.
- Verification was run against the repository: i18n parity, TypeScript, frontend build, `cargo check`, and `cargo test`.
- Field checks included installing the signed desktop build, using managed guest AI without a personal API key, and confirming that a chat run continues after switching away from the Chat tab.
- Generated text was reviewed against the code before it was committed. Documentation in this folder is tied to the files named in each section.

The assistant did not replace the team's responsibility for what shipped.

## Judge smoke-test flow (about 2 minutes)

No personal API key is required for the managed guest path.

1. Install `AegisPC_1.5.1_x64-setup.exe` from the v1.5.1 release. If SmartScreen appears, compare the file hash with `SHA256SUMS.txt`, then choose **More info → Run anyway**.
2. On first launch, walk or skip the six-step tour. Replay it later from the title-bar help button.
3. Open **Settings → Demo & Testing** and enable Simulation Mode. Trigger **App Crash 0xc0000005**, **RAM Bottleneck 89%**, or **Driver & Winget**.
4. Open the Action Plan console. Confirm each step shows a risk badge and the exact command. Approve one safe step or reject the plan.
5. Open **Rollback** and confirm the session is listed. Use rollback only for a reversible action.
6. Open **Chat** and send `Why is my PC feeling slow right now?`. Watch the live execution trace. Switch to Overview, wait, then return to Chat. The thinking state or the finished reply should still be there.
7. Guest managed AI allows **5 requests per day**. Signing in with Google raises the default allowance to **45 requests per day**.
8. Optional Cloud Remote path: install `AegisPC_Mobile_1.5.1_arm64-v8a.apk` or `AegisPC_Mobile_1.5.1_universal.apk`, sign in on the desktop and phone, turn on **Cloud Monitoring**, pair with the `XXXX-XXXX` code or QR, and confirm the phone Overview hydrates from `/v1/relay/status` plus `/v1/relay/snapshot`. Leave **Allow Remote Control** off unless the judge wants to approve a mutating action. Phone notifications for `device_message` and `approval_needed` are local Android notifications raised while the companion WebSocket is connected.

Local monitoring, Fleet, and Simulation Mode work without an account. Managed AI needs network access to `https://api.aegispc.web.id`. Cloud Remote and the Android companion require a signed-in account. Guest chat stays 100% local.
