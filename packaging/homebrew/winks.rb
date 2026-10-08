# Template for a Homebrew tap. The sha256 values are placeholders.
#
# After a GitHub Release exists:
# 1. Copy this file to github.com/WillCraig/homebrew-winks as Formula/winks.rb.
# 2. Set version and each url to that release tag.
# 3. Replace each sha256 with the matching line from the release SHA256SUMS.
# 4. brew install WillCraig/winks/winks
#
# Linux bottles built by the release workflow need the glibc of ubuntu-latest.
# The binary links libdbus statically. Storing the token still needs a
# secret-service daemon, or WINKS_TOKEN with no keychain.

class Winks < Formula
  desc "Command-line client for the Winks link shortener"
  homepage "https://github.com/WillCraig/winks-cli"
  version "0.1.0"
  license "MIT"

  on_macos do
    on_arm do
      url "https://github.com/WillCraig/winks-cli/releases/download/v0.1.0/winks-aarch64-apple-darwin.tar.gz"
      sha256 "0000000000000000000000000000000000000000000000000000000000000000"
    end
    on_intel do
      url "https://github.com/WillCraig/winks-cli/releases/download/v0.1.0/winks-x86_64-apple-darwin.tar.gz"
      sha256 "0000000000000000000000000000000000000000000000000000000000000000"
    end
  end

  on_linux do
    on_intel do
      url "https://github.com/WillCraig/winks-cli/releases/download/v0.1.0/winks-x86_64-unknown-linux-gnu.tar.gz"
      sha256 "0000000000000000000000000000000000000000000000000000000000000000"
    end
  end

  def install
    bin.install "winks"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/winks --version")
  end
end
