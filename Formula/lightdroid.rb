# Homebrew formula. This repository is its own tap:
#
#   brew tap franaguilera/lightdroid https://github.com/FranAguilera/light-ide-for-android
#   brew trust franaguilera/lightdroid
#   brew install lightdroid
#
# It builds from the tagged source on your machine; no prebuilt app is
# downloaded. release.sh keeps the tag and its commit below in step with
# Cargo.toml: Homebrew refuses the tag if it is not on that commit.
class Lightdroid < Formula
  desc "Light editor and fast code navigation for Android repositories"
  homepage "https://github.com/FranAguilera/light-ide-for-android"
  url "https://github.com/FranAguilera/light-ide-for-android.git",
      tag: "v0.11.0", revision: "3eb4fcb8ce2fc099ff7aa8344ed4df975520e529"
  license "Apache-2.0"
  head "https://github.com/FranAguilera/light-ide-for-android.git", branch: "main"

  depends_on "rustup" => :build
  depends_on :macos

  def install
    # The compiler is the one rust-toolchain.toml names, as for ./install.sh
    # and CI, fetched and verified by rustup into the build folder: nothing is
    # left in ~/.rustup or ~/.cargo.
    toolchain = File.read("rust-toolchain.toml")[/^channel\s*=\s*"([^"]+)"/, 1]
    odie "rust-toolchain.toml names no channel" if toolchain.nil?
    ENV["RUSTUP_HOME"] = buildpath/".rustup"
    ENV["CARGO_HOME"] = buildpath/".cargo"
    rustup = Formula["rustup"].opt_bin/"rustup"
    system rustup, "toolchain", "install", toolchain, "--profile", "minimal", "--no-self-update"
    # Not the toolchain file itself, which would also fetch the lint and
    # format tools that only development needs.
    ENV["RUSTUP_TOOLCHAIN"] = toolchain

    # Every dependency at the version and checksum in Cargo.lock: std_cargo_args
    # passes --locked, so the build stops if that file would have to change.
    system rustup, "run", toolchain, "cargo", "install", *std_cargo_args(path: "crates/lightdroid-cli")
    system rustup, "run", toolchain, "cargo", "install",
           *std_cargo_args(path: "crates/lightdroid-ide", root: libexec)

    # The editor runs from an app bundle, so the Dock shows its name and icon;
    # `lightdroid` starts it through this launcher.
    system "./bundle.sh", libexec/"bin/lightdroid-ide", prefix/"Light IDE for Android.app"
    rm_r libexec
    (bin/"lightdroid-ide").write <<~SH
      #!/bin/sh
      exec "#{opt_prefix}/Light IDE for Android.app/Contents/MacOS/lightdroid-ide" "$@"
    SH
    chmod 0755, bin/"lightdroid-ide"
  end

  def caveats
    <<~EOS
      Open a project with:
        lightdroid path/to/android/repo

      To also have the app in the Applications folder of your home folder
      (this replaces a copy that ./install.sh put there):
        mkdir -p ~/Applications
        rm -rf ~/Applications/"Light IDE for Android.app"
        ln -s "#{opt_prefix}/Light IDE for Android.app" ~/Applications/
    EOS
  end

  test do
    (testpath/"app/src/main/kotlin/Greeter.kt").write("package demo\n\nclass Greeter\n")
    system bin/"lightdroid", "index", testpath
    assert_match "Greeter.kt", shell_output("#{bin}/lightdroid def Greeter")
  end
end
