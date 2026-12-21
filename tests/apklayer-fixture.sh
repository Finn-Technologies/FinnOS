#!/usr/bin/env bash
# Self-contained test activity. No permissions, network access or third-party APK.
set -euo pipefail
sdk=${ANDROID_HOME:?}
jar=$(find "$sdk/platforms" -name android.jar | sort -V | tail -1)
bt=$(find "$sdk/build-tools" -mindepth 1 -maxdepth 1 -type d | sort -V | tail -1)
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT
dest=$PWD/finn-smoke.apk
cd "$dir"
cat > AndroidManifest.xml <<'XML'
<manifest xmlns:android="http://schemas.android.com/apk/res/android" package="org.finnos.windowsmoke" android:versionCode="1" android:versionName="1">
<uses-sdk android:minSdkVersion="26" android:targetSdkVersion="34"/>
<application android:label="FinnOS Window Smoke">
<activity android:name=".Main" android:exported="true">
<intent-filter><action android:name="android.intent.action.MAIN"/><category android:name="android.intent.category.LAUNCHER"/></intent-filter>
</activity></application></manifest>
XML
cat > Main.java <<'JAVA'
package org.finnos.windowsmoke;
public final class Main extends android.app.Activity {
    @Override public void onCreate(android.os.Bundle b) {
        super.onCreate(b);
        android.widget.TextView text = new android.widget.TextView(this);
        text.setText("FinnOS Window Smoke");
        setContentView(text);
    }
}
JAVA
javac --release 8 -classpath "$jar" -d . Main.java
"$bt/d8" --min-api 26 --lib "$jar" org/finnos/windowsmoke/Main.class
"$bt/aapt2" link -I "$jar" --manifest AndroidManifest.xml -o base.apk
zip -q base.apk classes.dex
"$bt/zipalign" 4 base.apk aligned.apk
keytool -genkeypair -keystore smoke.jks -storepass disposable -keypass disposable -alias smoke -keyalg RSA -validity 2 -dname CN=FinnSmoke
"$bt/apksigner" sign --ks smoke.jks --ks-pass pass:disposable --out "$dest" aligned.apk
"$bt/apksigner" verify "$dest"
