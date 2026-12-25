# Access databases for tests

Invented structure and synthetic data; they do not follow any real product.

- `praxis-2000.mdb`, `praxis-2010.accdb`: written by `Gen.java` with
  [Jackcess](https://jackcess.sourceforge.io/) 5.0.4, an implementation of the
  format that is independent of the `jetdb` crate openPrax reads with.
- `praxis-2000-kennwort.mdb`: the first file with the database password
  `Übung-1`, set by the test `password_of_old_files_is_respected`
  (`OPENPRAX_WRITE_LOCKED_MDB=<file>`). Jackcess reads the same password from
  it.
- `praxis-2010-kennwort.accdb`: the second file, encrypted by `encrypt.py` with
  the password `Übung-1`.
