#!/usr/bin/env bash
# Writes the Homebrew formula of release <tag> to stdout: the Apple Silicon archive, downloaded
# from <base-url>, with its checksum from <dist> (release-archive.sh's .sha256 file).
# Usage: homebrew-formula.sh <tag> <base-url> <dist>
set -euo pipefail

tag=$1
base=$2
dist=$3

file=$dist/lowtide-$tag-aarch64-apple-darwin.tar.gz.sha256
if [[ ! -f $file ]]; then
  echo "no $file" >&2
  exit 1
fi
sha=$(cut -d ' ' -f 1 "$file")

# The test asks for the version only: the sandbox of `brew test` need not let lowtide read the
# kernel's numbers.
cat << FORMULA
class Lowtide < Formula
  desc "Memory pressure of your Mac, in a terminal pane a few rows high"
  homepage "https://github.com/DokaDev/lowtide"
  url "$base/lowtide-$tag-aarch64-apple-darwin.tar.gz"
  sha256 "$sha"
  license any_of: ["MIT", "Apache-2.0"]

  depends_on arch: :arm64
  depends_on :macos

  def install
    bin.install "lowtide"
    doc.install "README.md", "THIRD-PARTY-NOTICES.html"
  end

  test do
    assert_equal "lowtide #{version}", shell_output("#{bin}/lowtide --version").strip
  end
end
FORMULA
