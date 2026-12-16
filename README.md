# SilverWolf

Reverse engineering toolkit for the turn based game.

## Disclaimer

This project is for education and research only. Using it to make cheats or anything else that breaks the game's terms of service is not permitted. You are responsible for how you use it.

SilverWolf is not affiliated with HoYoverse. The repository contains no game files, and the dumps must not be redistributed.

## Build

```sh
cargo build --release --manifest-path dumper/Cargo.toml
cargo build --release --manifest-path agent/Cargo.toml
```

## Usage

Put `silverwolf-dumper.exe` in the game folder and run it. The dump goes to `dumps/<client version>` there.

```sh
silverwolf-dumper
```

Run `silverwolf-dumper --help` for steps and options.

The agent `silverwolf_agent.dll` records network packets to `sessions/` in the game folder. The `recovery` step reads them to give protocol fields readable names.

## Contributing

Contributions are welcome. Feel free to open a pull request with a fix, an improvement or a new feature. See [CONTRIBUTING.md](CONTRIBUTING.md) for the checks and code style.
