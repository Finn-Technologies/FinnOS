# First-boot provisioning input

`finn-oobe-apply` takes one setup record on standard input. Supply a
nonempty `username` and `password` exactly once each, as separate
`key=value` lines. Only the first equals sign separates a key from its value.
The graphical setup application supplies the record directly. Keep passwords
out of command arguments, logs and shell history.

`--help` and `-h` display usage without reading input. Other command arguments,
empty input, missing credentials, duplicate credentials and malformed lines
fail before provisioning. A completed installation still rejects another
setup request. Run `python3 -m unittest discover -s tests -p test_oobe.py`
as an unprivileged user to exercise the temporary test root.
