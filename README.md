# App (Rust, std only)

A hello-world HTTP service: `GET /` answers 200 on port 8080.

    cargo run     # serve
    cargo test    # tests

`swarm.toml` configures SwarmWall; `Dockerfile` is the agent image (copy it to
`.swarm/Dockerfile`, see docs/new-repo.md).
