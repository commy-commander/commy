import test from "node:test";
import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { LAUNCHER_LAYERS, LAUNCHER_NAMES, NOTIFICATION_ICON, NOTIFICATION_SOUNDS, launcherIcon, withCommyNeeds, withCommyDependencies, withDebugSigning, withSigning, withNativeSymbols, DEBUG_KEY, UPLOAD_KEY, applicationId, firebaseValues, firebasePackages, readGoogleServices, pushSetup, PERMISSIONS, FEATURES, COMPONENTS, GRADLE_DEPENDENCIES, INVITE_LINKS, SIGN_IN_RETURN, EMAIL_CONFIRMED, MAX_SDK, STORE_APP, appVariant, linkFilters, withApplicationId, withAppName, launcherLayerSource } from "./android-project.mjs";

const generated = `<?xml version="1.0" encoding="utf-8"?>
<manifest xmlns:android="http://schemas.android.com/apk/res/android">
    <uses-permission android:name="android.permission.INTERNET" />

    <application
        android:label="@string/app_name">
        <activity
            android:launchMode="singleTask"
            android:name=".MainActivity"
            android:exported="true">
            <intent-filter>
                <action android:name="android.intent.action.MAIN" />
                <category android:name="android.intent.category.LAUNCHER" />
            </intent-filter>
        </activity>
    </application>
</manifest>
`;

test("adds every permission and feature once, before the application element", () => {
  const out = withCommyNeeds(generated);
  for (const name of [...PERMISSIONS, ...FEATURES]) {
    assert.equal(out.split(`"${name}"`).length - 1, 1, name);
    assert.ok(out.indexOf(`"${name}"`) < out.indexOf("<application"), name);
  }
});

test("running twice changes nothing", () => {
  const once = withCommyNeeds(generated);
  assert.equal(withCommyNeeds(once), once);
});

test("the hardware is optional so phones without a camera can still install", () => {
  const out = withCommyNeeds(generated);
  assert.match(out, /"android.hardware.camera" android:required="false"/);
});

test("the call service and relaunch screen are declared once, inside the application element", () => {
  const out = withCommyNeeds(withCommyNeeds(generated));
  for (const { name } of COMPONENTS) {
    assert.equal(out.split(`"${name}"`).length - 1, 1, name);
    assert.ok(out.indexOf(`"${name}"`) > out.indexOf("<application"), name);
    assert.ok(out.indexOf(`"${name}"`) < out.indexOf("</application>"), name);
  }
  assert.match(out, /android:exported="false" android:foregroundServiceType="microphone\|mediaPlayback"/);
  assert.match(out, /"\.RelaunchActivity" android:process=":relaunch"/);
  assert.match(out, /"\.ScreenShareService" android:exported="false" android:foregroundServiceType="mediaProjection"/);
});

test("a manifest without an application element is refused", () => {
  assert.throws(() => withCommyNeeds("<manifest></manifest>"));
});

const gradle = `plugins {
    id("com.android.application")
}

android {
    defaultConfig {
        applicationId = "chat.commy.mobile"
    }
}

dependencies {
    implementation("androidx.webkit:webkit:1.14.0")
}
`;

test("the push library is added to the app's dependencies once", () => {
  const out = withCommyDependencies(withCommyDependencies(gradle));
  for (const coordinate of GRADLE_DEPENDENCIES) {
    assert.equal(out.split(`implementation("${coordinate}")`).length - 1, 1, coordinate);
    assert.ok(out.indexOf(coordinate) > out.indexOf("dependencies {"), coordinate);
  }
  assert.ok(out.includes(`implementation("androidx.webkit:webkit:1.14.0")`));
});

test("a build file without a dependencies block is refused", () => {
  assert.throws(() => withCommyDependencies("android {}\n"));
});

test("the application id is read from the build file", () => {
  assert.equal(applicationId(gradle), "chat.commy.mobile");
  assert.equal(applicationId("android {}"), null);
});

const googleServices = {
  project_info: { project_number: "123456", project_id: "commy-test" },
  client: [
    { client_info: { mobilesdk_app_id: "1:123456:android:other", android_client_info: { package_name: "other.app" } }, api_key: [{ current_key: "other-key" }] },
    { client_info: { mobilesdk_app_id: "1:123456:android:abc", android_client_info: { package_name: "chat.commy.mobile" } }, api_key: [{ current_key: "AIza<&>\\'" }] },
  ],
};

test("Firebase settings come from the client for this package and are kept by the shrinker", () => {
  const xml = firebaseValues(JSON.stringify(googleServices), "chat.commy.mobile");
  assert.match(xml, /<string name="google_app_id" translatable="false">1:123456:android:abc<\/string>/);
  assert.match(xml, /<string name="gcm_defaultSenderId" translatable="false">123456<\/string>/);
  assert.match(xml, /<string name="project_id" translatable="false">commy-test<\/string>/);
  assert.ok(xml.includes("AIza&lt;&amp;&gt;\\\\\\'</string>"));
  assert.ok(!xml.includes("other-key"));
  assert.match(xml, /tools:keep="@string\/google_app_id,/);
});

test("no Firebase settings when the file has no app for this package or misses a value", () => {
  assert.equal(firebaseValues(googleServices, "chat.commy.elsewhere"), null);
  const noKey = structuredClone(googleServices);
  noKey.client[1].api_key = [];
  assert.equal(firebaseValues(noKey, "chat.commy.mobile"), null);
});

test("the wake-up receiver listens for Firebase messages without being exported", () => {
  const out = withCommyNeeds(generated);
  assert.match(out, /"\.WakeService" android:exported="false"><intent-filter><action android:name="com.google.firebase.MESSAGING_EVENT" \/>/);
});

test("GOOGLE_SERVICES_JSON may be the file itself, its base64 or a path", () => {
  const json = JSON.stringify(googleServices);
  const noFile = () => assert.fail("no file is read");
  assert.equal(readGoogleServices(json, noFile), json);
  assert.equal(readGoogleServices(Buffer.from(json).toString("base64"), noFile), json);
  assert.equal(readGoogleServices("C:\\keys\\google-services.json", path => `read ${path}`), "read C:\\keys\\google-services.json");
  assert.equal(readGoogleServices("  ", noFile), null);
  assert.equal(readGoogleServices(undefined, noFile), null);
});

test("the Android packages in the Firebase file can be listed to explain a mismatch", () => {
  assert.deepEqual(firebasePackages(JSON.stringify(googleServices)), ["other.app", "chat.commy.mobile"]);
  assert.deepEqual(firebasePackages({}), []);
});

test("push setup says why wake-ups are off for a missing file or another package", () => {
  assert.match(pushSetup(null, "chat.commy.mobile").note, /GOOGLE_SERVICES_JSON is not set/);
  const elsewhere = pushSetup(JSON.stringify(googleServices), "chat.commy.elsewhere");
  assert.equal(elsewhere.xml, null);
  assert.match(elsewhere.note, /other\.app, chat\.commy\.mobile, but this build is chat\.commy\.elsewhere/);
  const on = pushSetup(JSON.stringify(googleServices), "chat.commy.mobile");
  assert.match(on.xml, /google_app_id/);
  assert.match(on.note, /Push wake-ups are on/);
});

test("invite links open the main screen, once, through the commy scheme", () => {
  const out = withCommyNeeds(withCommyNeeds(generated));
  assert.equal(out.split(INVITE_LINKS).length - 1, 1);
  const main = out.indexOf('".MainActivity"');
  const filter = out.indexOf(INVITE_LINKS);
  assert.ok(filter > main && filter < out.indexOf("</activity>", main));
  assert.match(INVITE_LINKS, /android.intent.category.BROWSABLE/);
  assert.match(INVITE_LINKS, /android:scheme="commy" android:host="i"/);
});

test("the sign-in page hands back to the main screen through its own link, once", () => {
  const out = withCommyNeeds(withCommyNeeds(generated));
  assert.equal(out.split(SIGN_IN_RETURN).length - 1, 1);
  const main = out.indexOf('".MainActivity"');
  const filter = out.indexOf(SIGN_IN_RETURN);
  assert.ok(filter > main && filter < out.indexOf("</activity>", main));
  assert.match(SIGN_IN_RETURN, /android:scheme="commy" android:host="signed-in"/);
  const older = withCommyNeeds(generated).replace(SIGN_IN_RETURN, "");
  assert.equal(withCommyNeeds(older).split(SIGN_IN_RETURN).length - 1, 1, "an app made before the sign-in link gets it added");
  assert.equal(withCommyNeeds(older).split(INVITE_LINKS).length - 1, 1);
});

test("the email confirmed page opens the app through its own link, once", () => {
  const out = withCommyNeeds(withCommyNeeds(generated));
  assert.equal(out.split(EMAIL_CONFIRMED).length - 1, 1);
  const main = out.indexOf('".MainActivity"');
  const filter = out.indexOf(EMAIL_CONFIRMED);
  assert.ok(filter > main && filter < out.indexOf("</activity>", main));
  assert.match(EMAIL_CONFIRMED, /android:scheme="commy" android:host="email-confirmed"/);
});

test("the sign-in page and passkeys have their Android libraries", () => {
  for (const name of ["androidx.browser:browser:", "androidx.credentials:credentials:", "androidx.credentials:credentials-play-services-auth:"]) {
    assert.ok(GRADLE_DEPENDENCIES.some(coordinate => coordinate.startsWith(name)), name);
  }
});

test("the app lock has the Android library for Face Unlock, fingerprints and the phone's PIN", () => {
  assert.ok(GRADLE_DEPENDENCIES.some(coordinate => coordinate.startsWith("androidx.biometric:biometric:")));
});

test("a manifest without the main screen is refused", () => {
  assert.throws(() => withCommyNeeds(generated.replace('android:name=".MainActivity"', 'android:name=".Other"')), /MainActivity/);
});

test("the old Bluetooth permission only applies where Android still needs it for headsets", () => {
  const out = withCommyNeeds(generated);
  assert.match(out, /"android.permission.BLUETOOTH" android:maxSdkVersion="30"/);
  assert.equal(MAX_SDK["android.permission.BLUETOOTH"], 30);
});

const tauriGradle = `android {
    namespace = "chat.commy.mobile"
    buildTypes {
        getByName("debug") {
            isDebuggable = true
        }
        getByName("release") {
            optimization {
               enable = true
            }
        }
    }
}
`;

test("debug builds sign with the kept key when one is given, once", () => {
  const out = withDebugSigning(withDebugSigning(tauriGradle, "/home/runner/.android/debug.keystore"), "/home/runner/.android/debug.keystore");
  assert.equal(out.split("signingConfigs {").length - 1, 1);
  assert.ok(out.indexOf("signingConfigs {") < out.indexOf("buildTypes {"));
  assert.match(out, /^    signingConfigs \{\n        getByName\("debug"\) \{\n            storeFile = file\("\/home\/runner\/\.android\/debug\.keystore"\)$/m);
  assert.ok(out.includes(`keyAlias = "${DEBUG_KEY.keyAlias}"`));
  assert.ok(out.includes(`storePassword = "${DEBUG_KEY.storePassword}"`));
  assert.ok(out.includes(`keyPassword = "${DEBUG_KEY.keyPassword}"`));
});

test("without a kept key the build file is left alone", () => {
  assert.equal(withDebugSigning(tauriGradle, undefined), tauriGradle);
  assert.equal(withDebugSigning(tauriGradle, ""), tauriGradle);
});

test("a key path is written as a Kotlin string that cannot break out", () => {
  const out = withDebugSigning(tauriGradle, 'C:\\keys\\"$x".keystore');
  assert.ok(out.includes('storeFile = file("C:\\\\keys\\\\\\"\\$x\\".keystore")'));
});

test("a build file without build types is refused when a key is given", () => {
  assert.throws(() => withDebugSigning("android {\n}\n", "/k"));
});

test("release builds sign with the upload key and read its password from the environment", () => {
  const out = withSigning(tauriGradle, { releaseStore: "/runner/upload.jks" });
  assert.ok(out.includes('create("release") {\n            storeFile = file("/runner/upload.jks")'));
  assert.ok(out.includes(`storePassword = System.getenv("${UPLOAD_KEY.passwordEnv}")`));
  assert.ok(out.includes(`keyPassword = System.getenv("${UPLOAD_KEY.passwordEnv}")`));
  assert.ok(out.includes(`keyAlias = "${UPLOAD_KEY.alias}"`));
  assert.match(out, /getByName\("release"\) \{\n            signingConfig = signingConfigs\.getByName\("release"\)\n            optimization/);
  assert.ok(!out.includes('getByName("debug") {\n            storeFile'));
});

test("debug and release keys share one signing block, once", () => {
  const keys = { debugStore: "/d.keystore", releaseStore: "/u.jks" };
  const out = withSigning(withSigning(tauriGradle, keys), keys);
  assert.equal(out.split("signingConfigs {").length - 1, 1);
  assert.equal(out.split("signingConfig = ").length - 1, 1);
  assert.ok(out.indexOf('getByName("debug") {\n            storeFile') < out.indexOf('create("release")'));
});

test("a build file without a release build type is refused when an upload key is given", () => {
  const debugOnly = tauriGradle.replace(/        getByName\("release"\)[\s\S]*?\n        \}\n/, "");
  assert.ok(!debugOnly.includes("release"));
  assert.throws(() => withSigning(debugOnly, { releaseStore: "/u.jks" }), /release build type/);
});

test("release bundles carry the native symbol table for Play crash reports, once", () => {
  const out = withNativeSymbols(withNativeSymbols(withSigning(tauriGradle, { releaseStore: "/u.jks" })));
  assert.equal(out.split("debugSymbolLevel").length - 1, 1);
  assert.match(out, /getByName\("release"\) \{\n            ndk \{\n                debugSymbolLevel = "SYMBOL_TABLE"\n            \}\n            signingConfig = /);
  assert.ok(out.indexOf("debugSymbolLevel") > out.indexOf('getByName("release") {'));
  assert.equal(out.split("ndkPath").length - 1, 1);
  assert.match(out, /android \{\n    System\.getenv\("NDK_HOME"\)\?\.takeIf \{ it\.isNotBlank\(\) \}\?\.let \{ ndkPath = it \}\n    namespace/);
  const debugOnly = tauriGradle.replace(/        getByName\("release"\)[\s\S]*?\n        \}\n/, "");
  assert.equal(withNativeSymbols(debugOnly), debugOnly);
});

test("the launcher icon is an adaptive icon with a ground, the star and a one-colour layer", () => {
  const xml = launcherIcon();
  assert.match(xml, /^<\?xml version="1.0" encoding="utf-8"\?>\n<adaptive-icon /);
  for (const layer of ["background", "foreground", "monochrome"]) {
    assert.equal(xml.split(`<${layer} android:drawable="@drawable/${LAUNCHER_LAYERS[layer]}" />`).length - 1, 1, layer);
  }
  assert.deepEqual(LAUNCHER_NAMES, ["ic_launcher", "ic_launcher_round"]);
});

test("notifications show the star as a white shape on clear ground", () => {
  const png = readFileSync(new URL(`./android-icon/${NOTIFICATION_ICON}.png`, import.meta.url));
  assert.equal(png.toString("latin1", 1, 4), "PNG");
  assert.equal(png.readUInt32BE(16), 96);
  assert.equal(png.readUInt32BE(20), 96);
  assert.equal(png[25], 6, "the picture keeps its see-through ground");
  for (const name of ["WakePreviews.kt", "WakeService.kt", "CallService.kt", "ScreenShareService.kt"]) {
    const source = readFileSync(new URL(`./android/${name}`, import.meta.url), "utf8");
    assert.ok(!/setSmallIcon\(android\.R\.drawable\./.test(source), name);
    const icons = source.match(/\.setSmallIcon\(R\.drawable\.(\w+)\)/g) ?? [];
    assert.ok(icons.length > 0, name);
    for (const icon of icons) assert.equal(icon, `.setSmallIcon(R.drawable.${NOTIFICATION_ICON})`, name);
    assert.equal((source.match(/\.setColor\((WakePreviews\.)?ACCENT\)/g) ?? []).length, icons.length, name);
  }
  const wake = readFileSync(new URL("./android/WakePreviews.kt", import.meta.url), "utf8");
  assert.match(wake, /val ACCENT: Int = 0xFF3355FF\.toInt\(\)/, "the guide's ultramarine tints the star");
});

function wavSeconds(wav) {
  assert.equal(wav.toString("latin1", 0, 4), "RIFF");
  assert.equal(wav.toString("latin1", 8, 12), "WAVE");
  assert.equal(wav.readUInt16LE(20), 1, "plain PCM plays on every phone");
  const byteRate = wav.readUInt32LE(28);
  return (wav.length - 44) / byteRate;
}

test("message notifications play Commy's own sounds, a different one for direct messages", () => {
  assert.deepEqual(NOTIFICATION_SOUNDS, ["commy_message.wav", "commy_dm.wav"]);
  const previews = readFileSync(new URL("./android/WakePreviews.kt", import.meta.url), "utf8");
  for (const name of NOTIFICATION_SOUNDS) {
    assert.match(name, /^[a-z0-9_]+\.wav$/, "Android resource names");
    const seconds = wavSeconds(readFileSync(new URL(`./sounds/${name}`, import.meta.url)));
    assert.ok(seconds > 0.2 && seconds < 5, `${name} is a short alert`);
    assert.ok(previews.includes(`R.raw.${name.replace(".wav", "")}`), name);
  }
  const service = readFileSync(new URL("./android/WakeService.kt", import.meta.url), "utf8");
  assert.ok(![previews, service].some(source => /\bCHANNEL_ID = "messages"/.test(source)), "a channel keeps the sound it was made with, so sounded messages need new channels");
  assert.ok(previews.includes("deleteNotificationChannel(RETIRED_CHANNEL_ID)"), "the old silent-default channel leaves the phone's settings");
});

test("a phone shows a preview only when the named sender signed it", () => {
  assert.ok(GRADLE_DEPENDENCIES.some(coordinate => coordinate.startsWith("com.google.crypto.tink:tink-android:")));
  const previews = readFileSync(new URL("./android/WakePreviews.kt", import.meta.url), "utf8");
  const signature = readFileSync(new URL("./android/PreviewSignature.kt", import.meta.url), "utf8");
  assert.ok(previews.includes("if (!signedByAuthor(held, server, key, preview))"));
  assert.ok(previews.includes('held.optJSONObject("userKeys")') && previews.includes('optJSONObject("k")'), "direct and server senders both have keys");
  assert.ok(signature.includes('"commy-wake-preview-signed/v1"'), "the same signed layout as the sending app");
});

test("a wake-up carrying only your own message shows nothing", () => {
  const previews = readFileSync(new URL("./android/WakePreviews.kt", import.meta.url), "utf8");
  const service = readFileSync(new URL("./android/WakeService.kt", import.meta.url), "utf8");
  assert.ok(previews.includes('read.preview.optString("a") == me'), "a preview is yours when its signed author is you");
  const own = service.indexOf("sealed.all { WakePreviews.fromMe(this, it) }");
  assert.ok(own > 0 && own < service.indexOf('"New messages in Commy"'), "your own message skips the plain fallback alert");
});

test("every launcher layer ships as a square picture big enough for the largest screens", () => {
  for (const name of Object.values(LAUNCHER_LAYERS)) {
    const file = new URL(`./android-icon/${name}.png`, import.meta.url);
    assert.ok(existsSync(file), name);
    const png = readFileSync(file);
    assert.equal(png.toString("latin1", 1, 4), "PNG", name);
    assert.equal(png.readUInt32BE(16), 432, name);
    assert.equal(png.readUInt32BE(20), 432, name);
  }
});

const betaEnv = { COMMY_ANDROID_APP_ID: "chat.commy.mobile.beta", COMMY_APP_NAME: "Commy Beta", COMMY_LINK_SCHEME: "commy-beta" };

test("a build with no release values is the store app", () => {
  assert.deepEqual(appVariant({}), STORE_APP);
  assert.deepEqual(appVariant({ COMMY_ANDROID_APP_ID: "chat.commy.mobile", COMMY_APP_NAME: "Commy" }), STORE_APP);
});

test("the beta app gets its own app id, name, links and launcher background", () => {
  const beta = appVariant(betaEnv);
  assert.deepEqual(beta, { appId: "chat.commy.mobile.beta", name: "Commy Beta", scheme: "commy-beta", icons: "beta/" });
  const gradle = `android {\n    namespace = "chat.commy.mobile"\n    defaultConfig {\n        applicationId = "chat.commy.mobile"\n    }\n}\n`;
  const moved = withApplicationId(gradle, beta.appId);
  assert.equal(applicationId(moved), "chat.commy.mobile.beta");
  assert.match(moved, /namespace = "chat\.commy\.mobile"/, "the Kotlin package stays where the plugins look for it");
  assert.throws(() => withApplicationId("android {}", beta.appId), /applicationId/);
  const strings = `<resources>\n    <string name="app_name">Commy</string>\n    <string name="main_activity_title">Commy</string>\n</resources>\n`;
  const named = withAppName(strings, beta.name);
  assert.match(named, /<string name="app_name">Commy Beta<\/string>/);
  assert.match(named, /<string name="main_activity_title">Commy Beta<\/string>/);
  assert.throws(() => withAppName("<resources />", beta.name), /app_name/);
  assert.match(launcherLayerSource("commy_launcher_background", beta), /android-icon\/beta\/commy_launcher_background\.png$/);
  assert.match(launcherLayerSource("commy_launcher_foreground", beta), /android-icon\/commy_launcher_foreground\.png$/);
  assert.match(launcherLayerSource("commy_launcher_background", STORE_APP), /android-icon\/commy_launcher_background\.png$/);
  assert.ok(existsSync(new URL("./android-icon/beta/commy_launcher_background.png", import.meta.url)));
});

test("the beta app answers only its own links, so the store app keeps commy:// to itself", () => {
  const out = withCommyNeeds(withCommyNeeds(generated, { scheme: "commy-beta" }), { scheme: "commy-beta" });
  for (const { xml } of linkFilters("commy-beta")) assert.equal(out.split(xml).length - 1, 1);
  assert.ok(!out.includes('android:scheme="commy" '), "no commy:// filter in the beta app");
  assert.ok(out.includes('android:scheme="commy-beta" android:host="signed-in"'));
  assert.deepEqual(linkFilters().map(f => f.xml), [INVITE_LINKS, SIGN_IN_RETURN, EMAIL_CONFIRMED]);
});
