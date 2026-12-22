package com.battlefront.eternal.packer;

import android.Manifest;
import android.content.ActivityNotFoundException;
import android.content.Intent;
import android.content.pm.PackageManager;
import android.graphics.Color;
import android.graphics.Typeface;
import android.graphics.drawable.GradientDrawable;
import android.net.Uri;
import android.os.Build;
import android.os.Bundle;
import android.os.Environment;
import android.os.PowerManager;
import android.provider.DocumentsContract;
import android.provider.Settings;
import android.text.Editable;
import android.text.TextWatcher;
import android.util.TypedValue;
import android.view.Gravity;
import android.view.View;
import android.view.WindowInsets;
import android.widget.Button;
import android.widget.EditText;
import android.widget.LinearLayout;
import android.widget.ProgressBar;
import android.widget.ScrollView;
import android.widget.TextView;

import androidx.activity.ComponentActivity;
import androidx.activity.result.ActivityResultLauncher;
import androidx.activity.result.contract.ActivityResultContracts;
import androidx.core.content.ContextCompat;

import com.chaquo.python.Python;
import com.chaquo.python.android.AndroidPlatform;

import org.json.JSONObject;

import java.io.File;

public class MainActivity extends ComponentActivity implements PackerState.Listener {
    private EditText swbf1Input;
    private EditText swbf2Input;
    private EditText outPathInput;
    private TextView permStatusView;
    private Button grantPermButton;
    private Button batteryButton;
    private Button notificationButton;
    private TextView swbf1DetectView;
    private TextView swbf2DetectView;
    private TextView statusView;
    private TextView runtimeStatusView;
    private ProgressBar progressBar;
    private TextView logView;
    private ScrollView logScroll;
    private Button startButton;

    private int pickingTarget = 0; // 1 = swbf1, 2 = swbf2, 3 = output folder

    private final ActivityResultLauncher<Uri> folderPicker =
            registerForActivityResult(new ActivityResultContracts.OpenDocumentTree(), uri -> {
                if (uri == null) return;
                String resolved = resolveTreeUriToPath(uri);
                if (resolved == null) return;
                if (pickingTarget == 1) {
                    swbf1Input.setText(resolved);
                    updateDefaultOutputName();
                } else if (pickingTarget == 2) {
                    swbf2Input.setText(resolved);
                    updateDefaultOutputName();
                } else if (pickingTarget == 3) {
                    String currentName = new File(outPathInput.getText().toString().trim()).getName();
                    if (currentName.isEmpty()) currentName = "Battlefront-Eternal-content.bfepack";
                    outPathInput.setText(new File(resolved, currentName).getAbsolutePath());
                }
            });

    private final ActivityResultLauncher<String[]> legacyPermLauncher =
            registerForActivityResult(new ActivityResultContracts.RequestMultiplePermissions(), res -> refreshPermissionUi());

    @Override
    protected void onCreate(Bundle savedInstanceState) {
        super.onCreate(savedInstanceState);
        NativePacker.nativeInitLogging();

        ScrollView rootScroll = new ScrollView(this);
        rootScroll.setBackgroundColor(Color.parseColor("#0B111E"));
        rootScroll.setFillViewport(true);

        LinearLayout root = new LinearLayout(this);
        root.setOrientation(LinearLayout.VERTICAL);
        root.setPadding(dp(16), dp(20), dp(16), dp(20));
        rootScroll.addView(root);
        rootScroll.setOnApplyWindowInsetsListener((v, insets) -> {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
                android.graphics.Insets bars = insets.getInsets(WindowInsets.Type.systemBars());
                root.setPadding(dp(16) + bars.left, dp(16) + bars.top, dp(16) + bars.right, dp(16) + bars.bottom);
            } else {
                root.setPadding(dp(16), dp(20) + insets.getSystemWindowInsetTop(), dp(16), dp(20) + insets.getSystemWindowInsetBottom());
            }
            return insets;
        });

        TextView title = new TextView(this);
        title.setText("BATTLEFRONT ETERNAL PACKER");
        title.setTextColor(Color.WHITE);
        title.setTextSize(TypedValue.COMPLEX_UNIT_SP, 20f);
        title.setTypeface(Typeface.DEFAULT_BOLD);
        root.addView(title);

        TextView subtitle = new TextView(this);
        subtitle.setText("Create a .bfepack directly from SWBF1 / SWBF2 files on your device");
        subtitle.setTextColor(Color.parseColor("#9FB0CE"));
        subtitle.setTextSize(TypedValue.COMPLEX_UNIT_SP, 12f);
        subtitle.setPadding(0, dp(4), 0, dp(12));
        root.addView(subtitle);

        // Storage permission card
        LinearLayout permCard = makeCard();
        permStatusView = new TextView(this);
        permStatusView.setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f);
        permCard.addView(permStatusView);

        grantPermButton = makeButton("Grant storage permission", "#284B8C");
        grantPermButton.setOnClickListener(v -> requestStoragePermissions());
        LinearLayout.LayoutParams btnLp = new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT);
        btnLp.topMargin = dp(8);
        permCard.addView(grantPermButton, btnLp);
        batteryButton = makeButton("Allow long builds with the screen off", "#2A3244");
        batteryButton.setOnClickListener(v -> requestBackgroundPowerAccess());
        permCard.addView(batteryButton, btnLp);
        notificationButton = makeButton("Enable build progress notifications", "#2A3244");
        notificationButton.setOnClickListener(v ->
                legacyPermLauncher.launch(new String[]{Manifest.permission.POST_NOTIFICATIONS}));
        permCard.addView(notificationButton, btnLp);
        root.addView(permCard, cardParams());

        // SWBF1 card
        LinearLayout swbf1Card = makeCard();
        swbf1Card.addView(makeLabel("Star Wars: Battlefront (2004)"));
        swbf1Input = makeInput("/storage/emulated/0/... (optional)");
        swbf1Card.addView(swbf1Input);
        swbf1DetectView = makeSubStatus();
        swbf1Card.addView(swbf1DetectView);
        swbf1Card.addView(makeRowButtons(
                "Select Folder", "#1F3B6E", v -> { pickingTarget = 1; folderPicker.launch(null); },
                "Clear", "#2A3244", v -> swbf1Input.setText("")
        ));
        root.addView(swbf1Card, cardParams());

        // SWBF2 card
        LinearLayout swbf2Card = makeCard();
        swbf2Card.addView(makeLabel("Star Wars: Battlefront II (2005)"));
        swbf2Input = makeInput("/storage/emulated/0/... (optional)");
        swbf2Card.addView(swbf2Input);
        swbf2DetectView = makeSubStatus();
        swbf2Card.addView(swbf2DetectView);
        swbf2Card.addView(makeRowButtons(
                "Select Folder", "#1F3B6E", v -> { pickingTarget = 2; folderPicker.launch(null); },
                "Clear", "#2A3244", v -> swbf2Input.setText("")
        ));
        root.addView(swbf2Card, cardParams());

        // Output card
        LinearLayout outCard = makeCard();
        outCard.addView(makeLabel("Output .bfepack path"));
        File dl = Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS);
        outPathInput = makeInput("Path to .bfepack");
        outPathInput.setText(new File(dl, "Battlefront-Eternal-content.bfepack").getAbsolutePath());
        outCard.addView(outPathInput);
        Button pickOutDir = makeButton("Select Output Folder", "#1F3B6E");
        pickOutDir.setOnClickListener(v -> { pickingTarget = 3; folderPicker.launch(null); });
        LinearLayout.LayoutParams outBtnLp = new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT);
        outBtnLp.topMargin = dp(8);
        outCard.addView(pickOutDir, outBtnLp);
        root.addView(outCard, cardParams());

        // Build action button
        startButton = makeButton("BUILD .BFEPACK", "#E67E00");
        startButton.setTextSize(TypedValue.COMPLEX_UNIT_SP, 16f);
        startButton.setTypeface(Typeface.DEFAULT_BOLD);
        startButton.setOnClickListener(v -> onStartBuildClicked());
        LinearLayout.LayoutParams startLp = new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, dp(50));
        startLp.topMargin = dp(6);
        startLp.bottomMargin = dp(10);
        root.addView(startButton, startLp);

        // Progress & logs card
        LinearLayout progCard = makeCard();
        statusView = new TextView(this);
        statusView.setTextColor(Color.WHITE);
        statusView.setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f);
        progCard.addView(statusView);

        progressBar = new ProgressBar(this, null, android.R.attr.progressBarStyleHorizontal);
        progressBar.setMax(1000);
        LinearLayout.LayoutParams pbLp = new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT);
        pbLp.topMargin = dp(8);
        pbLp.bottomMargin = dp(8);
        progCard.addView(progressBar, pbLp);

        runtimeStatusView = new TextView(this);
        runtimeStatusView.setTextColor(Color.parseColor("#8FA4C7"));
        runtimeStatusView.setTextSize(TypedValue.COMPLEX_UNIT_SP, 11f);
        progCard.addView(runtimeStatusView);

        logScroll = new ScrollView(this);
        logScroll.setBackgroundColor(Color.parseColor("#070B14"));
        logScroll.setPadding(dp(8), dp(8), dp(8), dp(8));
        logView = new TextView(this);
        logView.setTextColor(Color.parseColor("#CBD5E1"));
        logView.setTextSize(TypedValue.COMPLEX_UNIT_SP, 11f);
        logView.setTypeface(Typeface.MONOSPACE);
        logScroll.addView(logView);
        LinearLayout.LayoutParams logLp = new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, dp(200));
        logLp.topMargin = dp(8);
        progCard.addView(logScroll, logLp);
        root.addView(progCard, cardParams());

        setContentView(rootScroll);

        TextWatcher watcher = new TextWatcher() {
            @Override public void beforeTextChanged(CharSequence s, int start, int count, int after) {}
            @Override public void onTextChanged(CharSequence s, int start, int before, int count) {}
            @Override public void afterTextChanged(Editable s) { refreshDetections(); }
        };
        swbf1Input.addTextChangedListener(watcher);
        swbf2Input.addTextChangedListener(watcher);

        initPythonCheck();
        refreshPermissionUi();
        refreshDetections();
    }

    @Override
    protected void onResume() {
        super.onResume();
        PackerState.setListener(this);
        refreshPermissionUi();
        refreshDetections();
        renderProgressState();
    }

    @Override
    protected void onPause() {
        PackerState.setListener(null);
        super.onPause();
    }

    @Override
    public void onStateChanged() {
        runOnUiThread(this::renderProgressState);
    }

    private void initPythonCheck() {
        try {
            if (!Python.isStarted()) {
                Python.start(new AndroidPlatform(getApplicationContext()));
            }
            String pyVer = Python.getInstance().getModule("sys").get("version").toString().split(" ")[0];
            runtimeStatusView.setText("Python " + pyVer + " + NativePacker loaded (ready)");
        } catch (Throwable t) {
            runtimeStatusView.setText("Runtime initialization failed: " + t.getMessage());
            runtimeStatusView.setTextColor(Color.parseColor("#F87171"));
        }
    }

    private boolean hasAllFilesAccess() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            return Environment.isExternalStorageManager();
        }
        return ContextCompat.checkSelfPermission(this, Manifest.permission.READ_EXTERNAL_STORAGE)
                == PackageManager.PERMISSION_GRANTED
                && ContextCompat.checkSelfPermission(this, Manifest.permission.WRITE_EXTERNAL_STORAGE)
                == PackageManager.PERMISSION_GRANTED;
    }

    private void requestStoragePermissions() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.R) {
            try {
                Intent i = new Intent(Settings.ACTION_MANAGE_APP_ALL_FILES_ACCESS_PERMISSION);
                i.setData(Uri.parse("package:" + getPackageName()));
                startActivity(i);
            } catch (Exception e) {
                startActivity(new Intent(Settings.ACTION_MANAGE_ALL_FILES_ACCESS_PERMISSION));
            }
        } else {
            legacyPermLauncher.launch(new String[]{
                    Manifest.permission.READ_EXTERNAL_STORAGE,
                    Manifest.permission.WRITE_EXTERNAL_STORAGE
            });
        }
    }

    private void requestBackgroundPowerAccess() {
        Intent request = new Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS);
        request.setData(Uri.fromParts("package", getPackageName(), null));
        try {
            startActivity(request);
        } catch (ActivityNotFoundException | SecurityException e) {
            startActivity(new Intent(Settings.ACTION_APPLICATION_DETAILS_SETTINGS, request.getData()));
        }
    }

    private void refreshPermissionUi() {
        if (hasAllFilesAccess()) {
            permStatusView.setText("File access: granted");
            permStatusView.setTextColor(Color.parseColor("#4ADE80"));
            grantPermButton.setVisibility(View.GONE);
        } else {
            permStatusView.setText("All files access is required (to read .lvl files and write .bfepack)");
            permStatusView.setTextColor(Color.parseColor("#FBBF24"));
            grantPermButton.setVisibility(View.VISIBLE);
        }
        PowerManager power = getSystemService(PowerManager.class);
        batteryButton.setVisibility(power.isIgnoringBatteryOptimizations(getPackageName()) ? View.GONE : View.VISIBLE);
        boolean needsNotifications = Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU
                && ContextCompat.checkSelfPermission(this, Manifest.permission.POST_NOTIFICATIONS)
                != PackageManager.PERMISSION_GRANTED;
        notificationButton.setVisibility(needsNotifications ? View.VISIBLE : View.GONE);
    }

    private void refreshDetections() {
        updateSingleDetection(swbf1Input.getText().toString().trim(), swbf1DetectView, "swbf1");
        updateSingleDetection(swbf2Input.getText().toString().trim(), swbf2DetectView, "swbf2");
    }

    private void updateSingleDetection(String raw, TextView outView, String expectedFamily) {
        if (raw.isEmpty()) {
            outView.setText("Not selected");
            outView.setTextColor(Color.parseColor("#8FA4C7"));
            return;
        }
        try {
            JSONObject obj = new JSONObject(NativePacker.nativeDetectGame(raw));
            if (obj.has("error")) {
                outView.setText(obj.getString("error"));
                outView.setTextColor(Color.parseColor("#F87171"));
                return;
            }
            String fam = obj.optString("family");
            String lvl = obj.optString("lvlPcDir");
            if (!expectedFamily.equals(fam)) {
                outView.setText("Detected " + fam + " (expected " + expectedFamily + "): " + lvl);
                outView.setTextColor(Color.parseColor("#F87171"));
            } else {
                outView.setText("Found: " + lvl);
                outView.setTextColor(Color.parseColor("#4ADE80"));
            }
        } catch (Throwable t) {
            outView.setText("Detection error: " + t.getMessage());
            outView.setTextColor(Color.parseColor("#F87171"));
        }
    }

    private void updateDefaultOutputName() {
        File current = new File(outPathInput.getText().toString().trim());
        File parent = current.getParentFile();
        if (parent == null) {
            parent = Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_DOWNLOADS);
        }
        boolean has1 = !swbf1Input.getText().toString().trim().isEmpty();
        boolean has2 = !swbf2Input.getText().toString().trim().isEmpty();
        String name = (has1 && has2) ? "Battlefront-Eternal-content.bfepack"
                : has1 ? "Battlefront-Eternal-SWBF1.bfepack"
                : has2 ? "Battlefront-Eternal-SWBF2.bfepack"
                : "Battlefront-Eternal-content.bfepack";
        outPathInput.setText(new File(parent, name).getAbsolutePath());
    }

    private void onStartBuildClicked() {
        if (PackerState.isRunning()) return;
        if (!hasAllFilesAccess()) {
            requestStoragePermissions();
            return;
        }
        String p1 = swbf1Input.getText().toString().trim();
        String p2 = swbf2Input.getText().toString().trim();
        String out = outPathInput.getText().toString().trim();
        if (p1.isEmpty() && p2.isEmpty()) {
            statusView.setText("Select at least one game folder (SWBF1 or SWBF2).");
            return;
        }
        if (out.isEmpty()) {
            statusView.setText("Specify an output .bfepack path.");
            return;
        }
        Intent svc = new Intent(this, PackerService.class);
        svc.putExtra(PackerService.EXTRA_SWBF1, p1);
        svc.putExtra(PackerService.EXTRA_SWBF2, p2);
        svc.putExtra(PackerService.EXTRA_OUT, out);
        try {
            ContextCompat.startForegroundService(this, svc);
        } catch (IllegalStateException | SecurityException e) {
            statusView.setText("Could not start packaging: " + e.getMessage());
        }
    }

    private void renderProgressState() {
        boolean running = PackerState.isRunning();
        startButton.setEnabled(!running);
        startButton.setAlpha(running ? 0.55f : 1.0f);
        int permille = PackerState.getProgressPermille();
        progressBar.setProgress(permille);
        statusView.setText(String.format("%s (%d%%)", PackerState.getStatusText(), permille / 10));
        logView.setText(PackerState.getLogsText());
        logScroll.post(() -> logScroll.fullScroll(View.FOCUS_DOWN));
    }

    private String resolveTreeUriToPath(Uri treeUri) {
        try {
            String docId = DocumentsContract.getTreeDocumentId(treeUri);
            String[] split = docId.split(":", 2);
            String volume = split[0];
            String rel = split.length > 1 ? split[1] : "";
            if ("primary".equalsIgnoreCase(volume)) {
                File base = Environment.getExternalStorageDirectory();
                return rel.isEmpty() ? base.getAbsolutePath() : new File(base, rel).getAbsolutePath();
            }
            if ("home".equalsIgnoreCase(volume)) {
                File base = new File(Environment.getExternalStorageDirectory(), "Documents");
                return rel.isEmpty() ? base.getAbsolutePath() : new File(base, rel).getAbsolutePath();
            }
            return rel.isEmpty() ? "/storage/" + volume : "/storage/" + volume + "/" + rel;
        } catch (Exception e) {
            return null;
        }
    }

    private LinearLayout makeCard() {
        LinearLayout box = new LinearLayout(this);
        box.setOrientation(LinearLayout.VERTICAL);
        box.setPadding(dp(12), dp(12), dp(12), dp(12));
        GradientDrawable bg = new GradientDrawable();
        bg.setColor(Color.parseColor("#141E33"));
        bg.setCornerRadius(dp(8));
        bg.setStroke(dp(1), Color.parseColor("#243352"));
        box.setBackground(bg);
        return box;
    }

    private LinearLayout.LayoutParams cardParams() {
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT);
        lp.bottomMargin = dp(10);
        return lp;
    }

    private TextView makeLabel(String text) {
        TextView tv = new TextView(this);
        tv.setText(text);
        tv.setTextColor(Color.WHITE);
        tv.setTextSize(TypedValue.COMPLEX_UNIT_SP, 14f);
        tv.setTypeface(Typeface.DEFAULT_BOLD);
        return tv;
    }

    private EditText makeInput(String hint) {
        EditText et = new EditText(this);
        et.setHint(hint);
        et.setHintTextColor(Color.parseColor("#64748B"));
        et.setTextColor(Color.WHITE);
        et.setTextSize(TypedValue.COMPLEX_UNIT_SP, 13f);
        et.setSingleLine(true);
        et.setBackgroundColor(Color.parseColor("#0B111E"));
        et.setPadding(dp(8), dp(8), dp(8), dp(8));
        LinearLayout.LayoutParams lp = new LinearLayout.LayoutParams(
                LinearLayout.LayoutParams.MATCH_PARENT, LinearLayout.LayoutParams.WRAP_CONTENT);
        lp.topMargin = dp(6);
        et.setLayoutParams(lp);
        return et;
    }

    private TextView makeSubStatus() {
        TextView tv = new TextView(this);
        tv.setTextSize(TypedValue.COMPLEX_UNIT_SP, 11f);
        tv.setPadding(0, dp(4), 0, dp(6));
        return tv;
    }

    private Button makeButton(String text, String colorHex) {
        Button btn = new Button(this);
        btn.setText(text);
        btn.setTextColor(Color.WHITE);
        btn.setAllCaps(false);
        GradientDrawable bg = new GradientDrawable();
        bg.setColor(Color.parseColor(colorHex));
        bg.setCornerRadius(dp(6));
        btn.setBackground(bg);
        return btn;
    }

    private LinearLayout makeRowButtons(
            String t1, String c1, View.OnClickListener l1,
            String t2, String c2, View.OnClickListener l2
    ) {
        LinearLayout row = new LinearLayout(this);
        row.setOrientation(LinearLayout.HORIZONTAL);
        row.setGravity(Gravity.CENTER_VERTICAL);
        Button b1 = makeButton(t1, c1);
        b1.setOnClickListener(l1);
        Button b2 = makeButton(t2, c2);
        b2.setOnClickListener(l2);

        LinearLayout.LayoutParams p1 = new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 2f);
        p1.rightMargin = dp(8);
        LinearLayout.LayoutParams p2 = new LinearLayout.LayoutParams(0, LinearLayout.LayoutParams.WRAP_CONTENT, 1f);
        row.addView(b1, p1);
        row.addView(b2, p2);
        return row;
    }

    private int dp(int v) {
        return Math.round(v * getResources().getDisplayMetrics().density);
    }
}
