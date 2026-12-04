#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
ROOT=$PWD
SDK=${ANDROID_HOME:-$HOME/Android/Sdk}
export ANDROID_HOME=$SDK
export ANDROID_NDK_ROOT=${ANDROID_NDK_ROOT:-${ANDROID_NDK_HOME:-$(ls -d "$SDK"/ndk/* | sort -V | tail -1)}}
export ANDROID_NDK_HOME=$ANDROID_NDK_ROOT
BT=$(ls -d "$SDK"/build-tools/* | sort -V | tail -1)
JAR=$(ls -d "$SDK"/platforms/android-3[4-9] 2>/dev/null | sort -V | tail -1)/android.jar
[ -f "$JAR" ] || { echo "no android.jar for API 34 or newer under $SDK/platforms" >&2; exit 1; }
KOTLIN_VERSION=2.4.21
KOTLIN_HOME=${KOTLIN_HOME:-$HOME/.cache/agentbench-android/kotlinc}
OUT=$ROOT/target/android
SRC=packaging/android/src
if [ -n "${RELEASE:-}" ]; then FLAG=--release; DEBUGGABLE=false; else FLAG=; DEBUGGABLE=true; fi
ABI=${ABI:-arm64-v8a}
case "$ABI" in arm64-v8a|x86_64) ;; *) echo "ABI must be arm64-v8a or x86_64" >&2; exit 1 ;; esac

if [ ! -x "$KOTLIN_HOME/bin/kotlinc" ]; then
    echo "fetching kotlinc $KOTLIN_VERSION"
    mkdir -p "$(dirname "$KOTLIN_HOME")"
    curl -fsSL -o /tmp/kotlinc.zip \
        "https://github.com/JetBrains/kotlin/releases/download/v$KOTLIN_VERSION/kotlin-compiler-$KOTLIN_VERSION.zip"
    unzip -q -o /tmp/kotlinc.zip -d "$(dirname "$KOTLIN_HOME")"
fi

JNI=$ROOT/target/android-jni
rm -rf "$JNI"
cargo ndk --platform 26 -t "$ABI" -o "$JNI" build -p vehiclebench-app --lib $FLAG
LIB=$JNI/$ABI/libvehiclebench_app.so
[ -f "$LIB" ] || { echo "cargo ndk did not produce $LIB" >&2; exit 1; }

rm -rf "$OUT"; mkdir -p "$OUT/dex" "$OUT/stage/lib/$ABI"
"$KOTLIN_HOME/bin/kotlinc" -nowarn -jvm-target 17 -cp "$JAR" -d "$OUT/classes.jar" "$SRC"/io/v0l/vehiclebench/*.kt
"$BT/d8" --min-api 26 --lib "$JAR" --output "$OUT/dex" "$OUT/classes.jar" "$KOTLIN_HOME/lib/kotlin-stdlib.jar"

VERSION=$(cargo pkgid -p vehiclebench-app | sed 's/.*[#@]//')
IFS=. read -r MAJOR MINOR PATCH <<<"${VERSION%%[-+]*}"
CODE=$((MAJOR * 10000 + MINOR * 100 + PATCH))
sed "s/@DEBUGGABLE@/$DEBUGGABLE/" packaging/android/AndroidManifest.xml > "$OUT/AndroidManifest.xml"
"$BT/aapt2" compile --dir packaging/android/res -o "$OUT/res.zip"
"$BT/aapt2" link -o "$OUT/base.apk" -I "$JAR" --manifest "$OUT/AndroidManifest.xml" \
    --min-sdk-version 26 --target-sdk-version 34 \
    --version-code "$CODE" --version-name "$VERSION" "$OUT/res.zip"
cp "$LIB" "$OUT/stage/lib/$ABI/"
cp "$OUT/dex/classes.dex" "$OUT/stage/classes.dex"
(cd "$OUT/stage" && zip -q -9 "$OUT/base.apk" classes.dex && zip -q -0 "$OUT/base.apk" "lib/$ABI/libvehiclebench_app.so")
"$BT/zipalign" -f -p 4 "$OUT/base.apk" "$OUT/aligned.apk"

if [ -n "${KEYSTORE:-}" ]; then
    "$BT/apksigner" sign --ks "$KEYSTORE" --ks-pass "pass:${KEYSTORE_PASS:?}" \
        --key-pass "pass:${KEY_PASS:-$KEYSTORE_PASS}" \
        ${KEY_ALIAS:+--ks-key-alias "$KEY_ALIAS"} --out "$OUT/vehiclebench.apk" "$OUT/aligned.apk"
    APK=$OUT/vehiclebench.apk
elif [ -n "${RELEASE:-}" ] && [ -n "${ALLOW_UNSIGNED:-}" ]; then
    APK=$OUT/vehiclebench-unsigned.apk
    cp "$OUT/aligned.apk" "$APK"
    echo "no KEYSTORE given: $APK is NOT signed and will not install until it is signed with apksigner"
elif [ -n "${RELEASE:-}" ]; then
    echo "a release build needs KEYSTORE (or ALLOW_UNSIGNED=1 for an unsigned APK)" >&2; exit 1
else
    "$BT/apksigner" sign --ks "$HOME/.android/debug.keystore" --ks-pass pass:android \
        --key-pass pass:android --out "$OUT/vehiclebench.apk" "$OUT/aligned.apk"
    APK=$OUT/vehiclebench.apk
fi
rm -f "$OUT/vehiclebench.apk.idsig"

LISTING=$(unzip -l "$APK")
grep -q "lib/$ABI/libvehiclebench_app.so" <<<"$LISTING" || { echo "APK has no native library" >&2; exit 1; }
[ "$(grep -c ' lib/' <<<"$LISTING")" = 1 ] || { echo "APK has libraries for other ABIs" >&2; exit 1; }
unzip -p "$APK" classes.dex > "$OUT/check.dex"
for cls in MainActivity Gatt Usb StreamPort FakeUsb; do
    grep -aq "Lio/v0l/vehiclebench/$cls;" "$OUT/check.dex" || { echo "APK has no $cls in classes.dex" >&2; exit 1; }
done
rm -f "$OUT/check.dex"
if [ -n "${RELEASE:-}" ]; then
    ! "$BT/aapt2" dump badging "$APK" | grep -q application-debuggable || { echo "release APK is debuggable" >&2; exit 1; }
fi
echo "built $APK"

if [ -n "${BUNDLE:-}" ]; then
    BUNDLETOOL=${BUNDLETOOL:-$HOME/.cache/agentbench-android/bundletool.jar}
    [ -f "$BUNDLETOOL" ] || { echo "BUNDLE needs BUNDLETOOL pointing at bundletool-all.jar" >&2; exit 1; }
    [ -n "${KEYSTORE:-}" ] || { echo "BUNDLE needs KEYSTORE" >&2; exit 1; }
    "$BT/aapt2" link --proto-format -o "$OUT/base-proto.apk" -I "$JAR" --manifest "$OUT/AndroidManifest.xml" \
        --min-sdk-version 26 --target-sdk-version 34 \
        --version-code "$CODE" --version-name "$VERSION" "$OUT/res.zip"
    rm -rf "$OUT/module"; mkdir -p "$OUT/module/manifest" "$OUT/module/dex" "$OUT/module/lib/$ABI"
    unzip -q -o "$OUT/base-proto.apk" -d "$OUT/module"
    mv "$OUT/module/AndroidManifest.xml" "$OUT/module/manifest/AndroidManifest.xml"
    cp "$OUT/stage/classes.dex" "$OUT/module/dex/classes.dex"
    cp "$LIB" "$OUT/module/lib/$ABI/"
    rm -f "$OUT/base-module.zip" "$OUT/vehiclebench.aab"
    (cd "$OUT/module" && zip -q -r -X "$OUT/base-module.zip" .)
    java -jar "$BUNDLETOOL" build-bundle --modules="$OUT/base-module.zip" --output="$OUT/vehiclebench.aab"
    ALIAS=${KEY_ALIAS:-$(keytool -list -keystore "$KEYSTORE" -storepass "$KEYSTORE_PASS" | awk -F, '/PrivateKeyEntry/{print $1; exit}')}
    jarsigner -keystore "$KEYSTORE" -storepass "$KEYSTORE_PASS" -keypass "${KEY_PASS:-$KEYSTORE_PASS}" \
        -sigalg SHA256withRSA -digestalg SHA-256 "$OUT/vehiclebench.aab" "$ALIAS"
    jarsigner -verify "$OUT/vehiclebench.aab" | grep -q "jar verified" || { echo "AAB signature did not verify" >&2; exit 1; }
    echo "built $OUT/vehiclebench.aab"
fi
