# SWPL on Android (Termux)

SWPL ships as a native `aarch64` Android binary. The supported way to run a
command-line toolchain on Android is inside
[Termux](https://termux.dev), so the Android release artifact is a tarball
(with `bin/swpl` and `share/swpl/stdlib`) rather than an APK.

## Install

Recommended: the one-line installer. On Termux it installs into
`$PREFIX` (`/data/data/com.termux/files/usr`) — the directory whose
`bin/` Termux already puts on `PATH`, the same place `pkg` installs
`python3` — so `swpl` runs as a plain command immediately, with no
`PATH` export to copy-paste:

```sh
# in Termux (https://f-droid.org/packages/com.termux/)
pkg install -y clang pkg-config   # C compiler etc. for `swpl build`
curl -fsSL https://raw.githubusercontent.com/silentwolfproject/swpl-core/v0.2.8/install.sh | bash
swpl version
```

Manual install from the release archive does the same thing — copy into
`$PREFIX`, **not** `~/.local` (`~/.local/bin` is not on Termux's `PATH`,
which is why installs there are simply not found):

```sh
curl -LO https://github.com/silentwolfproject/swpl-core/releases/download/v<VERSION>/swpl-<VERSION>-android-aarch64.tar.gz
tar -xzf swpl-<VERSION>-android-aarch64.tar.gz
cp -r bin share "$PREFIX"/
swpl version
```

Upgrading an old v0.1.0 install that landed in `~/.local/bin/swpl`:
just re-run the installer above — it installs into `$PREFIX/bin` and
removes the verified stale `~/.local/bin/swpl` so it cannot shadow the
new binary.

The binary is standalone: the C runtime is embedded in it, so no source
checkout is needed at build time. `swpl check` and `swpl ast` work with
just the tarball. `swpl build` / `swpl run` additionally need a C
compiler in Termux:

```sh
pkg install -y clang
CC=clang swpl run hello.swpl
```

Optional native bindings that need OpenSSL/libcurl/Tk development libraries
are not bundled in the Android binary; core language, stdlib, and package
management work the same as on desktop platforms.
