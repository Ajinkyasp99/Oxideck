# Releasing OxiDeck

| Workflow | Starts on | Does |
| --- | --- | --- |
| `ci.yml` | pull requests and `main` | Checks and tests both apps |
| `marketing-website.yml` | changes to the website | Tests it, and from `main` puts it on GitHub Pages |
| `release.yml` | a tag such as `v0.4.0` | Builds the `.deb` and the `.apk`, and publishes them as a GitHub release |

## Once, before the first release

1. **Make the repository public.** Visitors can't download releases of a private repository, and GitHub Pages needs a paid plan for one.
2. **Turn on the website.** In Settings, Pages, set the source to **GitHub Actions**.
3. **Make a signing key** for the Android app:

   ```sh
   keytool -genkeypair -keystore oxideck-release.jks -alias oxideck \
     -keyalg RSA -keysize 4096 -validity 10000
   ```

   Keep the file and its password somewhere safe, outside this repository. Android only updates an app with the same key, so without it nobody can update.

4. **Add these secrets** in Settings, Secrets and variables, Actions:

   | Secret | Value |
   | --- | --- |
   | `ANDROID_KEYSTORE_BASE64` | the output of `base64 -w0 oxideck-release.jks` |
   | `ANDROID_KEYSTORE_PASSWORD` | the password of the file |
   | `ANDROID_KEY_ALIAS` | `oxideck` |
   | `ANDROID_KEY_PASSWORD` | the same password, unless you chose another for the key |

A phone with an app that you built yourself has another key. Remove that app once, install the published one, and pair again.

## Every release

1. Set the new version in `hub/Cargo.toml`, in `android/app/build.gradle.kts` (`versionName`, and add one to `versionCode`) and in `marketing-website/index.html` (`softwareVersion`). Run `cargo check` in `hub/` to update `Cargo.lock`. `scripts/version.sh` tells you if they differ.
2. Merge it to `main` and wait for CI.
3. Tag it:

   ```sh
   git tag v0.4.0
   git push origin v0.4.0
   ```

The website's download buttons always lead to the latest release. A version with a dash, such as `1.0.0-beta.1`, becomes a pre-release, which the buttons skip.

To try the build without publishing, open Actions, **Release**, **Run workflow**. The files are at the bottom of the run's page.
