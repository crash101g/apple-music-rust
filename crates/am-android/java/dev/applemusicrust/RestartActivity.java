package dev.applemusicrust;

import android.app.Activity;
import android.content.Intent;
import android.os.Bundle;
import android.os.Process;

/**
 * Runs in a process of its own: ends the app's old one, opens the app anew and
 * goes away.
 */
public class RestartActivity extends Activity {
    static final String OLD_PROCESS = "old-process";

    @Override
    protected void onCreate(Bundle state) {
        super.onCreate(state);
        int old = getIntent().getIntExtra(OLD_PROCESS, 0);
        if (old != 0) {
            Process.killProcess(old);
        }
        startActivity(new Intent(this, MainActivity.class)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK | Intent.FLAG_ACTIVITY_CLEAR_TASK));
        finish();
        Process.killProcess(Process.myPid());
    }
}
