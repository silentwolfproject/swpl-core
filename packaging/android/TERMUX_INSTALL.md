# SWPL on Android (Termux)

SWPL ships as a native `aarch64` Android binary. The supported way to run a
command-line toolchain on Android is inside
[Termux](https://termux.dev), so the Android release artifact is a tarball
(with `bin/swpl` and `share/swpl/stdlib`) rather than an APK.

## Install

```sh
# in Termux (https://f-droid.org/packages/com.termux/)
pkg install -y clang pkg-config   # C compiler etc. for `swpl build`
curl -LO https://github.com/silentwolfproject/swpl-core/releases/download/v<VERSION>/swpl-<VERSION>-android-aarch64.tar.gz
tar -xzf swpl-<VERSION>-android-aarch64.tar.gz
mkdir -p ~/.local
cp -r bin share ~/.local/
export PATH="$HOME/.local/bin:$PATH"
swpl version
```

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
