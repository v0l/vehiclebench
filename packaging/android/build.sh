#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
ROOT=$PWD
SDK=${ANDROID_HOME:-$HOME/Android/Sdk}
export ANDROID_HOME=$SDK
export ANDROID_NDK_ROOT=${ANDROID_NDK_ROOT:-$(ls -d "$SDK"/ndk/* | sort -V | tail -1)}
export ANDROID_NDK_HOME=$ANDROID_NDK_ROOT
BT=$(ls -d "$SDK"/build-tools/* | sort -V | tail -1)
JAR=$(ls -d "$SDK"/platforms/android-* | sort -V | tail -1)/android.jar
OUT=$ROOT/target/android
if [ -n "${RELEASE:-}" ]; then FLAG=--release; DEBUGGABLE=false; else FLAG=; DEBUGGABLE=true; fi
ABI=${ABI:-arm64-v8a}
case "$ABI" in arm64-v8a|x86_64) ;; *) echo "ABI must be arm64-v8a or x86_64" >&2; exit 1 ;; esac

JNI=$ROOT/target/android-jni
rm -rf "$JNI"
cargo ndk --platform 26 -t "$ABI" -o "$JNI" build -p diagbench-app --lib $FLAG
LIB=$JNI/$ABI/libdiagbench_app.so
[ -f "$LIB" ] || { echo "cargo ndk did not produce $LIB" >&2; exit 1; }

rm -rf "$OUT"; mkdir -p "$OUT"
VERSION=$(cargo pkgid -p diagbench-app | sed 's/.*[#@]//')
IFS=. read -r MAJOR MINOR PATCH <<<"${VERSION%%[-+]*}"
CODE=$((MAJOR * 10000 + MINOR * 100 + PATCH))
sed "s/@DEBUGGABLE@/$DEBUGGABLE/" packaging/android/AndroidManifest.xml > "$OUT/AndroidManifest.xml"
"$BT/aapt2" link -o "$OUT/base.apk" -I "$JAR" --manifest "$OUT/AndroidManifest.xml" \
    --min-sdk-version 26 --target-sdk-version 34 \
    --version-code "$CODE" --version-name "$VERSION"
mkdir -p "$OUT/stage/lib/$ABI"
cp "$LIB" "$OUT/stage/lib/$ABI/"
(cd "$OUT/stage" && zip -q -0 "$OUT/base.apk" "lib/$ABI/libdiagbench_app.so")
"$BT/zipalign" -f -p 4 "$OUT/base.apk" "$OUT/aligned.apk"
if [ -n "${KEYSTORE:-}" ]; then
    "$BT/apksigner" sign --ks "$KEYSTORE" --ks-pass "pass:${KEYSTORE_PASS:?}" \
        --key-pass "pass:${KEY_PASS:-$KEYSTORE_PASS}" \
        ${KEY_ALIAS:+--ks-key-alias "$KEY_ALIAS"} --out "$OUT/diagbench.apk" "$OUT/aligned.apk"
elif [ -n "${RELEASE:-}" ]; then
    echo "a release build needs KEYSTORE" >&2; exit 1
else
    "$BT/apksigner" sign --ks "$HOME/.android/debug.keystore" --ks-pass pass:android \
        --key-pass pass:android --out "$OUT/diagbench.apk" "$OUT/aligned.apk"
fi
rm -f "$OUT/diagbench.apk.idsig"
unzip -l "$OUT/diagbench.apk" | grep -q "lib/$ABI/libdiagbench_app.so" || { echo "APK has no native library" >&2; exit 1; }
echo "built $OUT/diagbench.apk"
