package ph.sagapps.testwallet;

import android.app.Activity;
import android.content.Intent;
import android.net.Uri;
import android.os.Bundle;
import android.widget.Button;
import android.widget.LinearLayout;
import android.widget.ScrollView;
import android.widget.TextView;
import java.time.Instant;
import java.util.regex.Pattern;

public final class WalletActivity extends Activity {
    private static final Pattern UUID = Pattern.compile("[0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12}");
    // Process-local so the synthetic reply is available for the Maestro replay case.
    private static Uri previousReply;
    private LinearLayout content;

    @Override
    public void onCreate(Bundle stateBundle) {
        super.onCreate(stateBundle);
        Uri request = getIntent().getData();
        if (!Intent.ACTION_VIEW.equals(getIntent().getAction()) || request == null
            || !"sagapps-test-wallet".equals(request.getScheme())) {
            finish();
            return;
        }
        String state = request.getQueryParameter("state");
        if (state == null || !UUID.matcher(state).matches()) {
            finish();
            return;
        }
        ScrollView scroll = new ScrollView(this);
        content = new LinearLayout(this);
        content.setOrientation(LinearLayout.VERTICAL);
        int padding = Math.round(20 * getResources().getDisplayMetrics().density);
        content.setPadding(padding, padding, padding, padding);
        scroll.addView(content);
        setContentView(scroll);
        label("Sagapps Local Test Wallet", 24);

        if ("select".equals(request.getHost())) {
            label("Choose the disposable wallet for local testing.", 16);
            button("Use disposable wallet", () ->
                deliver(callback("selected", state).appendQueryParameter("address", FixtureSigner.ADDRESS).build()));
            button("Cancel signing", () -> deliver(callback("cancelled", state).build()));
            if (previousReply != null) button("Replay previous reply", () -> deliver(previousReply));
            return;
        }
        String id = request.getQueryParameter("challenge_id");
        String message = request.getQueryParameter("message");
        if (!"sign".equals(request.getHost()) || id == null || !UUID.matcher(id).matches()) {
            finish();
            return;
        }
        if (FixtureSigner.accepts(message, id, Instant.now())) {
            label(message, 14);
            button("Sign local challenge", () -> {
                if (!FixtureSigner.accepts(message, id, Instant.now())) {
                    deliver(callback("cancelled", state).appendQueryParameter("challenge_id", id).build());
                    return;
                }
                previousReply = callback("signed", state).appendQueryParameter("challenge_id", id)
                    .appendQueryParameter("signature", FixtureSigner.sign(message)).build();
                deliver(previousReply);
            });
        } else {
            label("The local signing request is invalid or expired.", 16);
        }
        button("Cancel signing", () ->
            deliver(callback("cancelled", state).appendQueryParameter("challenge_id", id).build()));
    }

    private void label(String text, int size) {
        TextView label = new TextView(this);
        label.setText(text);
        label.setTextSize(size);
        content.addView(label);
    }

    private void button(String text, Runnable run) {
        Button button = new Button(this);
        button.setText(text);
        button.setAllCaps(false);
        button.setOnClickListener(view -> run.run());
        content.addView(button);
    }

    private Uri.Builder callback(String path, String state) {
        return new Uri.Builder().scheme("sagapps").authority("wallet-callback")
            .appendPath(path).appendQueryParameter("state", state);
    }

    private void deliver(Uri reply) {
        Intent intent = new Intent(Intent.ACTION_VIEW, reply).setPackage("ph.sagapps.pilot");
        startActivity(intent);
        finish();
    }
}
