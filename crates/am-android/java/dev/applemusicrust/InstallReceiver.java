package dev.applemusicrust;

import android.content.BroadcastReceiver;
import android.content.Context;
import android.content.Intent;

import java.util.function.Consumer;

/**
 * Hears from Android how the installation of an update goes. It is in the
 * manifest and not exported, so that no other app can speak in its place.
 */
public class InstallReceiver extends BroadcastReceiver {
    static volatile Consumer<Intent> listener;

    @Override
    public void onReceive(Context context, Intent intent) {
        Consumer<Intent> current = listener;
        if (current != null) {
            current.accept(intent);
        }
    }
}
