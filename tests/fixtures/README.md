# Synthetic Arma3Sync protocol fixtures

These small gzip streams contain Java Object Serialization records with the
class names and field layouts read by Armasync. They contain invented addon
names, an example.test hostname, and nonfunctional credentials. They replace
unavailable private repository dumps; they are not snapshots of a live server.

Regenerate with `python3 scripts/generate-fixtures.py` from the project root.
The generator records the serialization grammar directly, so a JDK is not
needed. Tests cover AutoConfig, Events/HashMap membership, nested addon paths,
duplicate addon names, empty-file sentinels, and path traversal rejection.

`serverinfo.gz` is the exception: Arma3Sync 2026.4's own `ServerInfo` class wrote
it, with two invented folders in `hiddenFolderPaths`.

## arma3sync

Settings with invented values, written by Arma3Sync's own classes:
`original` by version 1.6.92, `fork` by github.com/vpzbrig21/Arma3Sync 2026.4.
To regenerate, compile `Make.java` with the `domain` and `constant` packages of
that version and run `java Make original|fork <folder>`.
