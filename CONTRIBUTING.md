# Contributing to OxiDeck

Anyone can [open an issue](https://github.com/Ajinkyasp99/Oxideck/issues) or send a pull request. Only the author, [Ajinkya Patil](https://github.com/Ajinkyasp99), merges pull requests into `main`, and decides which ones to accept.

## Send a pull request

1. For a large change, open an issue first, so we can agree on it before you do the work.
2. Fork the repository, and make your change on a new branch in your fork.
3. Run the tests for what you changed:

   ```sh
   (cd hub && cargo fmt --check && cargo clippy --locked --all-targets -- -D warnings && cargo test --locked)
   (cd android && ./gradlew testDebugUnitTest lintDebug)
   node --test tests/marketing-website.test.mjs
   ```

4. Open a pull request to `main`, and say what it changes and why.

## License

OxiDeck is under the [MIT License](LICENSE). By sending a pull request, you agree that your change is under the same license. You may use, change and share your own copy as the license allows.
