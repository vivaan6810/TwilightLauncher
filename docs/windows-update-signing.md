# Windows setup update signing

Automatic setup updates require a trusted public key compiled into the installed launcher and a matching signature on the next installer. Builds without the key offer the manual GitHub download. Previously distributed binaries cannot gain trust retroactively.

Generate one Ed25519 key pair on a trusted machine outside the repository using OpenSSL 3 and a Bash shell. Keep the private PEM out of chat, logs and source control. Back it up in a secure location.

```bash
umask 077
openssl genpkey -algorithm ED25519 -out twilight-update.pem
openssl pkey -in twilight-update.pem -pubout -outform DER | tail -c 32 | od -An -v -tx1 | tr -d ' \n'
echo
```

In the repository's Actions settings, set the variable `TWILIGHT_UPDATE_PUBLIC_KEY` to the 64 lowercase hex characters printed above and the secret `TWILIGHT_UPDATE_PRIVATE_KEY` to the complete PEM. Configure both before building the first trusted release. Keep the same pair across releases. Restrict write access to the workflow and release branches. The signing step runs only in the release job.

## Checking the configured pair

Before a release, prove the variable and the secret agree without publishing anything:

```bash
gh workflow run build.yml --ref main -f verify_signing=true
```

The **Check update signing keys** job reads both values, derives the public key from the secret and compares it with the variable. On a mismatch it fails with the key the secret actually derives, so you can paste that value into `TWILIGHT_UPDATE_PUBLIC_KEY` and run the check again. It signs nothing, builds nothing and publishes nothing. Whitespace around the variable and a PEM pasted as one line with literal `\n` escapes are both tolerated.

The release workflow signs the version, installer filename and SHA-256 digest with a trailing newline after each field and a TwilightLauncher domain prefix. It uploads a 64-byte detached signature beside each NSIS installer. The launcher checks the signature, verifies the streamed digest and checks the file again before starting setup. An invalid signature blocks installation. No private key ships in the binaries.

Before promoting an update, test two consecutive signed builds in a Windows VM. Verify silent restart, normal close without restart, cancellation, metered download deferral, retention of accounts and profile folders, Windows installer failure recovery and rejection of a changed installer or signature. A release built without the public key requires a manual upgrade to a trusted build.
