package dev.bcore.app;

import android.app.Activity;
import android.graphics.Color;
import android.graphics.Typeface;
import android.os.Bundle;
import android.view.ViewGroup;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;

/** Read-only BCore 26.3 status panel backed by the JNI/FFI boundary. */
public final class MainActivity extends Activity {
    private long handle;

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        int padding = Math.round(16 * getResources().getDisplayMetrics().density);
        root.setPadding(padding, padding, padding, padding);

        TextView title = new TextView(this);
        title.setText("BCore 26.3 — local snapshot");
        title.setTextSize(22);
        title.setTypeface(Typeface.DEFAULT_BOLD);
        root.addView(title);

        TextView output = new TextView(this);
        output.setTextSize(14);
        output.setTypeface(Typeface.MONOSPACE);
        output.setTextColor(Color.rgb(20, 20, 20));
        root.addView(output, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.MATCH_PARENT,
                ViewGroup.LayoutParams.WRAP_CONTENT));

        Button refresh = new Button(this);
        refresh.setText("Refresh");
        refresh.setOnClickListener(view -> output.setText(readStatus()));
        root.addView(refresh, new LinearLayout.LayoutParams(
                ViewGroup.LayoutParams.WRAP_CONTENT,
                ViewGroup.LayoutParams.WRAP_CONTENT));

        ScrollView scroll = new ScrollView(this);
        scroll.setFitsSystemWindows(true);
        scroll.addView(root);
        setContentView(scroll);
        output.setText(readStatus());
    }

    private String readStatus() {
        try {
            if (handle == 0) {
                handle = NativeStatus.createServer();
                if (handle == 0) return "Failed to create local snapshot";
            }
            return "ABI " + NativeStatus.abiVersion()
                    + "\nprotocol " + NativeStatus.serverProtocol(handle)
                    + " / data " + NativeStatus.serverDataVersion(handle)
                    + "\n\n/health\n" + NativeStatus.healthJson(handle)
                    + "\n\n/metrics\n" + NativeStatus.metricsJson(handle)
                    + "\n\n/players\n" + NativeStatus.playersJson(handle);
        } catch (LinkageError error) {
            return "JNI/FFI unavailable: " + error;
        }
    }

    @Override
    protected void onDestroy() {
        if (handle != 0) {
            NativeStatus.destroyServer(handle);
            handle = 0;
        }
        super.onDestroy();
    }
}
