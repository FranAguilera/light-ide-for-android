# Homebrew formula. This repository is its own tap:
#
#   brew tap franaguilera/lightdroid https://github.com/FranAguilera/light-ide-for-android
#   brew trust franaguilera/lightdroid
#   brew install lightdroid
#
# It builds from the tagged source on your machine; nothing prebuilt is
# downloaded. release.sh keeps the tag below in step with Cargo.toml.
class Lightdroid < Formula
  desc "Light editor and fast code navigation for Android repositories"
  homepage "https://github.com/FranAguilera/light-ide-for-android"
  url "https://github.com/FranAguilera/light-ide-for-android.git", tag: "v0.1.1"
  license "Apache-2.0"
  head "https://github.com/FranAguilera/light-ide-for-android.git", branch: "main"

  depends_on "rust" => :build
  depends_on :macos

  def install
    # Every dependency at the version and checksum in Cargo.lock: std_cargo_args
    # passes --locked, so the build stops if that file would have to change.
    system "cargo", "install", *std_cargo_args(path: "crates/lightdroid-cli")
    system "cargo", "install", *std_cargo_args(path: "crates/lightdroid-ide", root: libexec)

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

      To also have the app in your Applications folder:
        ln -sfn "#{opt_prefix}/Light IDE for Android.app" ~/Applications/
    EOS
  end

  test do
    (testpath/"app/src/main/kotlin/Greeter.kt").write("package demo\n\nclass Greeter\n")
    system bin/"lightdroid", "index", testpath
    assert_match "Greeter.kt", shell_output("#{bin}/lightdroid def Greeter")
  end
end
