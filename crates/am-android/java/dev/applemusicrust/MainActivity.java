package dev.applemusicrust;

import android.app.Activity;
import android.app.NativeActivity;
import android.app.PendingIntent;
import android.content.ClipData;
import android.content.ClipboardManager;
import android.content.Context;
import android.content.Intent;
import android.content.pm.PackageInstaller;
import android.content.res.Configuration;
import android.database.Cursor;
import android.graphics.Rect;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Handler;
import android.os.Looper;
import android.os.Process;
import android.provider.OpenableColumns;
import android.provider.Settings;
import android.security.keystore.KeyGenParameterSpec;
import android.security.keystore.KeyProperties;
import android.text.Editable;
import android.text.InputType;
import android.text.Selection;
import android.text.TextUtils;
import android.util.Log;
import android.view.KeyEvent;
import android.view.View;
import android.view.WindowManager;
import android.view.inputmethod.BaseInputConnection;
import android.view.inputmethod.EditorInfo;
import android.view.inputmethod.ExtractedText;
import android.view.inputmethod.ExtractedTextRequest;
import android.view.inputmethod.InputConnection;
import android.view.inputmethod.InputMethodManager;
import android.widget.FrameLayout;

import java.io.File;
import java.io.FileInputStream;
import java.io.FileOutputStream;
import java.io.InputStream;
import java.io.OutputStream;
import java.nio.ByteBuffer;
import java.nio.charset.StandardCharsets;
import java.security.KeyStore;
import java.util.concurrent.CountDownLatch;
import java.util.concurrent.TimeUnit;
import java.util.concurrent.atomic.AtomicReference;

import javax.crypto.Cipher;
import javax.crypto.KeyGenerator;
import javax.crypto.SecretKey;
import javax.crypto.spec.GCMParameterSpec;

/**
 * Native UI activity. Playback and the Rust audio engine live in the process
 * alongside {@link PlaybackService} and survive Activity recreation.
 */
public class MainActivity extends NativeActivity {
    private static final String TAG = "AppleMusicRust";
    private static final String KEY_ALIAS = "dev.applemusicrust.session_key";
    private static final byte[] MAGIC = "AMR2".getBytes(StandardCharsets.US_ASCII);
    private static final int GCM_IV_LEN = 12;
    private static final int GCM_TAG_BITS = 128;
    private static final int REQ_PICK_FILE = 4101;
    private static final long EXIT_WAIT_MS = 4000;
    /** How long the question of Android whether to install may stay without an answer. */
    private static final long INSTALL_WAIT_MINUTES = 10;
    private static final String CANCELLED = "cancelled";

    private final Handler mainHandler = new Handler(Looper.getMainLooper());
    private volatile CountDownLatch pickLatch;
    private final AtomicReference<String> pickedPath = new AtomicReference<>(null);
    private ImeView imeView;
    private volatile boolean imeWanted = false;
    private volatile int imeKind = 0;
    private int keyboardCover = 0;
    /** The keyboard is open on a TV. */
    private boolean tvKeyboard = false;

    private static native void nativeCommitText(String text);
    private static native void nativeImeKey(int keycode);
    private static native void nativeKeyboardCover(int pixels);

    private final class ImeView extends View {
        ImeView(Context context) {
            super(context);
            setFocusable(true);
            setFocusableInTouchMode(true);
        }

        /** Back closes the keyboard of a TV here, since it does not tell when it closes. */
        @Override
        public boolean onKeyPreIme(int keyCode, KeyEvent event) {
            if (keyCode != KeyEvent.KEYCODE_BACK || !tvKeyboard) {
                return super.onKeyPreIme(keyCode, event);
            }
            if (event.getAction() == KeyEvent.ACTION_UP) {
                showSoftKeyboard(false, imeKind);
            }
            return true;
        }

        @Override
        public boolean onCheckIsTextEditor() {
            return imeWanted;
        }

        @Override
        public InputConnection onCreateInputConnection(EditorInfo outAttrs) {
            outAttrs.inputType = inputType();
            outAttrs.imeOptions = EditorInfo.IME_FLAG_NO_EXTRACT_UI | EditorInfo.IME_ACTION_DONE;
            outAttrs.initialSelStart = 0;
            outAttrs.initialSelEnd = 0;
            return new FieldConnection(this);
        }
    }

    /**
     * Keeps the text typed since the keyboard came up, as a field of Android does: a phone
     * that controls a TV reads it back and replaces parts of it. Rust gets the difference.
     */
    private final class FieldConnection extends BaseInputConnection {
        /** The most backspaces sent for text typed before the keyboard came up. */
        private static final int MOST_ERASED = 256;

        private final View view;
        private final Composition sent = new Composition();
        private int batches = 0;

        FieldConnection(View view) {
            super(view, true);
            this.view = view;
        }

        private void erase(int count) {
            for (int i = 0; i < count; i++) {
                nativeImeKey(KeyEvent.KEYCODE_DEL);
            }
        }

        /** Sends what changed, once the keyboard is done with a group of edits. */
        private boolean changed() {
            if (batches > 0) {
                return true;
            }
            Editable text = getEditable();
            String typed = sent.replace(text.toString());
            erase(sent.erased());
            if (!typed.isEmpty()) {
                nativeCommitText(typed);
            }
            InputMethodManager imm = getSystemService(InputMethodManager.class);
            if (imm != null) {
                imm.updateSelection(view, Selection.getSelectionStart(text),
                        Selection.getSelectionEnd(text), getComposingSpanStart(text),
                        getComposingSpanEnd(text));
            }
            return true;
        }

        @Override
        public boolean beginBatchEdit() {
            batches++;
            return true;
        }

        @Override
        public boolean endBatchEdit() {
            if (batches > 0) {
                batches--;
                changed();
            }
            return batches > 0;
        }

        @Override
        public boolean setComposingText(CharSequence text, int newCursorPosition) {
            super.setComposingText(text != null ? text : "", newCursorPosition);
            return changed();
        }

        @Override
        public boolean commitText(CharSequence text, int newCursorPosition) {
            super.commitText(text != null ? text : "", newCursorPosition);
            return changed();
        }

        @Override
        public boolean setComposingRegion(int start, int end) {
            super.setComposingRegion(start, end);
            return changed();
        }

        @Override
        public boolean setSelection(int start, int end) {
            super.setSelection(start, end);
            return changed();
        }

        @Override
        public boolean deleteSurroundingText(int beforeLength, int afterLength) {
            int here = Math.max(0, Selection.getSelectionStart(getEditable()));
            super.deleteSurroundingText(beforeLength, afterLength);
            changed();
            // The field may hold text from before the keyboard came up.
            erase(Math.min(Math.max(0, beforeLength - here), MOST_ERASED));
            return true;
        }

        @Override
        public ExtractedText getExtractedText(ExtractedTextRequest request, int flags) {
            Editable text = getEditable();
            ExtractedText all = new ExtractedText();
            all.text = text.toString();
            all.partialStartOffset = -1;
            all.partialEndOffset = -1;
            all.selectionStart = Math.max(0, Selection.getSelectionStart(text));
            all.selectionEnd = Math.max(0, Selection.getSelectionEnd(text));
            all.flags = ExtractedText.FLAG_SINGLE_LINE;
            return all;
        }

        private void backspace() {
            Editable text = getEditable();
            int start = Math.max(0, Selection.getSelectionStart(text));
            int end = Math.max(0, Selection.getSelectionEnd(text));
            if (start != end) {
                text.delete(Math.min(start, end), Math.max(start, end));
                changed();
            } else if (start == 0) {
                erase(1);
            } else {
                text.delete(TextUtils.getOffsetBefore(text, start), start);
                changed();
            }
        }

        @Override
        public boolean sendKeyEvent(KeyEvent event) {
            if (event.getAction() == KeyEvent.ACTION_DOWN) {
                int code = event.getKeyCode();
                if (code == KeyEvent.KEYCODE_DEL) {
                    backspace();
                    return true;
                }
                if (code == KeyEvent.KEYCODE_ENTER || code == KeyEvent.KEYCODE_TAB
                        || code == KeyEvent.KEYCODE_FORWARD_DEL) {
                    nativeImeKey(code);
                    return true;
                }
                int ch = event.getUnicodeChar();
                if (ch > 0) {
                    finishComposingText();
                    return commitText(new String(Character.toChars(ch)), 1);
                }
            }
            return super.sendKeyEvent(event);
        }
    }

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        if (Build.VERSION.SDK_INT >= 28) {
            WindowManager.LayoutParams lp = getWindow().getAttributes();
            lp.layoutInDisplayCutoutMode =
                    WindowManager.LayoutParams.LAYOUT_IN_DISPLAY_CUTOUT_MODE_SHORT_EDGES;
            getWindow().setAttributes(lp);
        }
        super.onCreate(savedInstanceState);
        // A wide screen would show the keyboard at the start, before any field asks for it.
        getWindow().setSoftInputMode(WindowManager.LayoutParams.SOFT_INPUT_STATE_ALWAYS_HIDDEN
                | WindowManager.LayoutParams.SOFT_INPUT_ADJUST_RESIZE);
        imeView = new ImeView(this);
        addContentView(imeView, new FrameLayout.LayoutParams(1, 1));
    }

    @Override
    public void onGlobalLayout() {
        super.onGlobalLayout();
        tellKeyboardCover();
    }

    /** The kind of the field, which a phone that controls a TV shows too. */
    private int inputType() {
        switch (imeKind) {
            case 1:
                return InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_EMAIL_ADDRESS
                        | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS;
            case 2:
                return InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_VARIATION_PASSWORD;
            case 3:
                return InputType.TYPE_CLASS_NUMBER;
            default:
                // On a phone this keeps the keyboard from changing the words.
                return InputType.TYPE_CLASS_TEXT | InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS
                        | (isTelevision() ? 0 : InputType.TYPE_TEXT_VARIATION_VISIBLE_PASSWORD);
        }
    }

    private boolean isTelevision() {
        int mode = getResources().getConfiguration().uiMode & Configuration.UI_MODE_TYPE_MASK;
        return mode == Configuration.UI_MODE_TYPE_TELEVISION;
    }

    /** Tells Rust how much of the bottom of the window the keyboard takes. */
    private void tellKeyboardCover() {
        View window = getWindow().getDecorView();
        Rect visible = new Rect();
        window.getWindowVisibleDisplayFrame(visible);
        int covered = window.getHeight() - visible.bottom;
        // Less than that is a bar of the system.
        covered = covered > window.getHeight() / 7 ? covered : 0;
        if (tvKeyboard) {
            // The keyboard of a TV floats over the app and says that it covers nothing.
            covered = Math.max(covered, window.getHeight() * 9 / 20);
        }
        if (covered != keyboardCover) {
            keyboardCover = covered;
            nativeKeyboardCover(covered);
        }
    }

    /** Called from Rust JNI to close the app for good: nothing of it stays in memory. */
    public void exitApp() {
        runOnUiThread(() -> {
            stopService(new Intent(this, PlaybackService.class));
            finishAndRemoveTask();
            Thread shutdown = new Thread(PlaybackService::shutDownEngine, "shutdown");
            shutdown.start();
            new Thread(() -> {
                try {
                    // An engine that hangs does not keep the app open.
                    shutdown.join(EXIT_WAIT_MS);
                } catch (InterruptedException ignored) {
                }
                Process.killProcess(Process.myPid());
            }, "exit").start();
        });
    }

    /**
     * Called from Rust JNI before an update. Whether this app may install one; if not, the
     * settings where that is allowed are opened.
     */
    public boolean mayInstallPackages() {
        if (getPackageManager().canRequestPackageInstalls()) {
            return true;
        }
        runOnUiThread(() -> {
            Intent[] places = {
                new Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES,
                        Uri.parse("package:" + getPackageName())),
                new Intent(Settings.ACTION_MANAGE_UNKNOWN_APP_SOURCES),
                new Intent(Settings.ACTION_SECURITY_SETTINGS),
                new Intent(Settings.ACTION_SETTINGS),
            };
            // Not every TV has all of them.
            for (Intent place : places) {
                try {
                    startActivity(place);
                    return;
                } catch (Exception e) {
                    Log.i(TAG, "no settings for " + place.getAction());
                }
            }
        });
        return false;
    }

    /**
     * Called from Rust JNI, on a thread that may wait, to install an update of this app. Android
     * asks first, and only takes a package with the same signature. It ends this process to
     * replace the app, so what is returned is why it did not: {@link #CANCELLED} or an error.
     */
    public String installPackage(String path) {
        CountDownLatch done = new CountDownLatch(1);
        AtomicReference<String> answer = new AtomicReference<>(CANCELLED);
        PackageInstaller installer = getPackageManager().getPackageInstaller();
        int id = -1;
        try {
            File file = new File(path);
            PackageInstaller.SessionParams params = new PackageInstaller.SessionParams(
                    PackageInstaller.SessionParams.MODE_FULL_INSTALL);
            params.setAppPackageName(getPackageName());
            params.setSize(file.length());
            id = installer.createSession(params);
            InstallReceiver.listener = status -> followInstall(status, answer, done);
            try (PackageInstaller.Session session = installer.openSession(id)) {
                try (InputStream in = new FileInputStream(file);
                        OutputStream out = session.openWrite("app", 0, file.length())) {
                    byte[] buffer = new byte[64 * 1024];
                    int read;
                    while ((read = in.read(buffer)) > 0) {
                        out.write(buffer, 0, read);
                    }
                    session.fsync(out);
                }
                // Android adds its answer to the intent.
                int flags = PendingIntent.FLAG_UPDATE_CURRENT
                        | (Build.VERSION.SDK_INT >= 31 ? PendingIntent.FLAG_MUTABLE : 0);
                Intent status = new Intent(this, InstallReceiver.class);
                session.commit(PendingIntent.getBroadcast(this, id, status, flags)
                        .getIntentSender());
            }
            if (!done.await(INSTALL_WAIT_MINUTES, TimeUnit.MINUTES)) {
                installer.abandonSession(id);
            }
        } catch (Exception e) {
            Log.w(TAG, "update not installed", e);
            answer.set(String.valueOf(e.getMessage()));
            if (id != -1) {
                try {
                    installer.abandonSession(id);
                } catch (Exception ignored) {
                }
            }
        } finally {
            InstallReceiver.listener = null;
        }
        return answer.get();
    }

    private void followInstall(Intent status, AtomicReference<String> answer, CountDownLatch done) {
        int code = status.getIntExtra(PackageInstaller.EXTRA_STATUS,
                PackageInstaller.STATUS_FAILURE);
        String message = status.getStringExtra(PackageInstaller.EXTRA_STATUS_MESSAGE);
        Log.i(TAG, "update: status " + code + " " + message);
        if (code == PackageInstaller.STATUS_PENDING_USER_ACTION) {
            Intent question = status.getParcelableExtra(Intent.EXTRA_INTENT);
            try {
                startActivity(question);
                return;
            } catch (Exception e) {
                message = String.valueOf(e.getMessage());
            }
        }
        boolean refused = code == PackageInstaller.STATUS_FAILURE_ABORTED
                || code == PackageInstaller.STATUS_SUCCESS;
        answer.set(refused ? CANCELLED : message != null ? message : "status " + code);
        done.countDown();
    }

    public void keepScreenAwake(boolean awake) {
        runOnUiThread(() -> {
            if (awake) getWindow().addFlags(android.view.WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
            else getWindow().clearFlags(android.view.WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON);
        });
    }

    /** Called from Rust JNI to show or hide the Android soft keyboard. */
    public void showSoftKeyboard(boolean show, int kind) {
        imeWanted = show;
        imeKind = kind;
        mainHandler.post(() -> {
            InputMethodManager imm = getSystemService(InputMethodManager.class);
            if (imm == null || imeView == null) {
                return;
            }
            if (show) {
                imeView.setFocusable(true);
                imeView.setFocusableInTouchMode(true);
                imeView.requestFocus();
                // A tap may have moved to another place or field: the word that
                // was being composed is no longer the one before the cursor.
                imm.restartInput(imeView);
                boolean shown = imm.showSoftInput(imeView, 0);
                Log.i(TAG, "showSoftKeyboard(true) -> " + shown);
                tvKeyboard = shown && isTelevision();
            } else {
                imm.hideSoftInputFromWindow(imeView.getWindowToken(), 0);
                tvKeyboard = false;
            }
            tellKeyboardCover();
        });
    }

    @Override
    public void onWindowFocusChanged(boolean hasFocus) {
        super.onWindowFocusChanged(hasFocus);
        if (hasFocus && imeWanted) {
            showSoftKeyboard(true, imeKind);
        }
    }

    @Override
    protected void onResume() {
        super.onResume();
        Intent service = new Intent(this, PlaybackService.class);
        if (Build.VERSION.SDK_INT >= 26) {
            startForegroundService(service);
        } else {
            startService(service);
        }
    }

    @Override
    protected void onDestroy() {
        Log.i(TAG, "MainActivity onDestroy (isChangingConfigurations=" + isChangingConfigurations() + ")");
        if (pickLatch != null) {
            pickLatch.countDown();
        }
        super.onDestroy();
    }

    /** Called from Rust JNI to open an https/http URL in the Android browser. */
    public boolean openUrl(String url) {
        if (url == null || url.isEmpty()) {
            return false;
        }
        try {
            Intent intent = new Intent(Intent.ACTION_VIEW, Uri.parse(url));
            intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK);
            startActivity(intent);
            return true;
        } catch (Exception e) {
            Log.w(TAG, "openUrl failed", e);
            return false;
        }
    }

    /** Called from Rust JNI to encrypt sensitive bytes using AndroidKeyStore AES-256-GCM. */
    public byte[] protectSecret(byte[] plain) {
        if (plain == null) {
            return null;
        }
        try {
            SecretKey key = getOrCreateKey();
            Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
            cipher.init(Cipher.ENCRYPT_MODE, key);
            byte[] iv = cipher.getIV();
            byte[] ciphertext = cipher.doFinal(plain);
            ByteBuffer buf = ByteBuffer.allocate(MAGIC.length + iv.length + ciphertext.length);
            buf.put(MAGIC);
            buf.put(iv);
            buf.put(ciphertext);
            return buf.array();
        } catch (Exception e) {
            Log.e(TAG, "protectSecret failed", e);
            return null;
        }
    }

    /** Called from Rust JNI to decrypt bytes previously encrypted by {@link #protectSecret}. */
    public byte[] unprotectSecret(byte[] blob) {
        if (blob == null || blob.length <= MAGIC.length + GCM_IV_LEN) {
            return null;
        }
        for (int i = 0; i < MAGIC.length; i++) {
            if (blob[i] != MAGIC[i]) {
                return null;
            }
        }
        try {
            SecretKey key = getOrCreateKey();
            Cipher cipher = Cipher.getInstance("AES/GCM/NoPadding");
            GCMParameterSpec spec = new GCMParameterSpec(GCM_TAG_BITS, blob, MAGIC.length, GCM_IV_LEN);
            cipher.init(Cipher.DECRYPT_MODE, key, spec);
            int offset = MAGIC.length + GCM_IV_LEN;
            return cipher.doFinal(blob, offset, blob.length - offset);
        } catch (Exception e) {
            Log.e(TAG, "unprotectSecret failed", e);
            return null;
        }
    }

    private SecretKey getOrCreateKey() throws Exception {
        KeyStore ks = KeyStore.getInstance("AndroidKeyStore");
        ks.load(null);
        if (ks.containsAlias(KEY_ALIAS)) {
            return ((KeyStore.SecretKeyEntry) ks.getEntry(KEY_ALIAS, null)).getSecretKey();
        }
        KeyGenerator gen = KeyGenerator.getInstance(KeyProperties.KEY_ALGORITHM_AES, "AndroidKeyStore");
        gen.init(new KeyGenParameterSpec.Builder(
                KEY_ALIAS,
                KeyProperties.PURPOSE_ENCRYPT | KeyProperties.PURPOSE_DECRYPT)
                .setBlockModes(KeyProperties.BLOCK_MODE_GCM)
                .setEncryptionPaddings(KeyProperties.ENCRYPTION_PADDING_NONE)
                .setKeySize(256)
                .build());
        return gen.generateKey();
    }

    /**
     * Called from a background Rust thread to open Android's Storage Access Framework
     * document picker and copy the selected file into app-private storage.
     */
    public String pickFile(String mimeType) {
        CountDownLatch latch = new CountDownLatch(1);
        pickedPath.set(null);
        pickLatch = latch;
        mainHandler.post(() -> {
            try {
                Intent intent = new Intent(Intent.ACTION_OPEN_DOCUMENT);
                intent.addCategory(Intent.CATEGORY_OPENABLE);
                intent.setType(mimeType != null && !mimeType.isEmpty() ? mimeType : "*/*");
                startActivityForResult(intent, REQ_PICK_FILE);
            } catch (Exception e) {
                Log.w(TAG, "pickFile launch failed", e);
                latch.countDown();
            }
        });
        try {
            latch.await(120, TimeUnit.SECONDS);
        } catch (InterruptedException ignored) {
            Thread.currentThread().interrupt();
        }
        return pickedPath.get();
    }

    @Override
    protected void onActivityResult(int requestCode, int resultCode, Intent data) {
        super.onActivityResult(requestCode, resultCode, data);
        if (requestCode == REQ_PICK_FILE) {
            String path = null;
            if (resultCode == Activity.RESULT_OK && data != null && data.getData() != null) {
                path = copyPickedDocument(data.getData());
            }
            pickedPath.set(path);
            CountDownLatch latch = pickLatch;
            if (latch != null) {
                latch.countDown();
            }
        }
    }

    private String copyPickedDocument(Uri uri) {
        try {
            String name = queryDisplayName(uri);
            File dir = new File(getFilesDir(), "imports");
            if (!dir.exists() && !dir.mkdirs()) {
                return null;
            }
            File dst = new File(dir, name);
            try (InputStream in = getContentResolver().openInputStream(uri);
                 FileOutputStream out = new FileOutputStream(dst)) {
                if (in == null) {
                    return null;
                }
                byte[] buf = new byte[16384];
                int n;
                while ((n = in.read(buf)) > 0) {
                    out.write(buf, 0, n);
                }
            }
            return dst.getAbsolutePath();
        } catch (Exception e) {
            Log.w(TAG, "Failed to copy picked document", e);
            return null;
        }
    }

    private String queryDisplayName(Uri uri) {
        String fallback = "imported_" + System.currentTimeMillis();
        try (Cursor cursor = getContentResolver().query(uri, null, null, null, null)) {
            if (cursor != null && cursor.moveToFirst()) {
                int idx = cursor.getColumnIndex(OpenableColumns.DISPLAY_NAME);
                if (idx >= 0) {
                    String raw = cursor.getString(idx);
                    if (raw != null && !raw.isEmpty()) {
                        return new File(raw).getName();
                    }
                }
            }
        } catch (Exception ignored) {
        }
        return fallback;
    }

    /** Called from Rust JNI to read plain text from the Android clipboard. */
    public String getClipboardText() {
        if (Looper.myLooper() == Looper.getMainLooper()) {
            return readClipboardOnMainThread();
        }
        AtomicReference<String> result = new AtomicReference<>("");
        CountDownLatch latch = new CountDownLatch(1);
        mainHandler.post(() -> {
            try {
                result.set(readClipboardOnMainThread());
            } finally {
                latch.countDown();
            }
        });
        try {
            latch.await(500, TimeUnit.MILLISECONDS);
        } catch (InterruptedException ignored) {
            Thread.currentThread().interrupt();
        }
        return result.get();
    }

    /** Called from Rust JNI to write plain text to the Android clipboard. */
    public void setClipboardText(String text) {
        String safe = text != null ? text : "";
        if (Looper.myLooper() == Looper.getMainLooper()) {
            writeClipboardOnMainThread(safe);
            return;
        }
        mainHandler.post(() -> writeClipboardOnMainThread(safe));
    }

    private String readClipboardOnMainThread() {
        ClipboardManager cm = getSystemService(ClipboardManager.class);
        if (cm == null || !cm.hasPrimaryClip()) {
            return "";
        }
        ClipData clip = cm.getPrimaryClip();
        if (clip == null || clip.getItemCount() == 0) {
            return "";
        }
        CharSequence seq = clip.getItemAt(0).coerceToText(this);
        return seq != null ? seq.toString() : "";
    }

    private void writeClipboardOnMainThread(String text) {
        ClipboardManager cm = getSystemService(ClipboardManager.class);
        if (cm != null) {
            cm.setPrimaryClip(ClipData.newPlainText("Apple Music Rust", text));
        }
    }
}
