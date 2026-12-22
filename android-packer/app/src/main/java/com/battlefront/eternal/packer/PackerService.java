package com.battlefront.eternal.packer;

import android.annotation.SuppressLint;
import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.os.Build;
import android.os.Handler;
import android.os.IBinder;
import android.os.Looper;
import android.os.PowerManager;
import android.os.SystemClock;

import androidx.core.app.NotificationCompat;

import com.chaquo.python.PyObject;
import com.chaquo.python.Python;
import com.chaquo.python.android.AndroidPlatform;

import org.json.JSONObject;

import java.io.File;
import java.util.concurrent.ExecutorService;
import java.util.concurrent.Executors;

public class PackerService extends Service {
    public static final String EXTRA_SWBF1 = "swbf1";
    public static final String EXTRA_SWBF2 = "swbf2";
    public static final String EXTRA_OUT = "out";

    private static final String CHANNEL_ID = "bfe_packer_channel";
    private static final int NOTIF_ID = 1001;

    private final ExecutorService executor = Executors.newSingleThreadExecutor();
    private final Handler main = new Handler(Looper.getMainLooper());
    private PowerManager.WakeLock wakeLock;
    private volatile String interruption;
    private long lastProgressNotification;

    @Override
    public IBinder onBind(Intent intent) {
        return null;
    }

    @Override
    public void onCreate() {
        super.onCreate();
        ensureNotificationChannel();
        NativePacker.nativeInitLogging();
    }

    @Override
    @SuppressLint("WakeLockTimeout") // Held only while the foreground service owns an active job.
    public int onStartCommand(Intent intent, int flags, int startId) {
        if (intent == null || PackerState.isRunning()) {
            if (wakeLock == null) stopSelf();
            return START_NOT_STICKY;
        }
        final String swbf1 = intent.getStringExtra(EXTRA_SWBF1);
        final String swbf2 = intent.getStringExtra(EXTRA_SWBF2);
        final String outPath = intent.getStringExtra(EXTRA_OUT);

        try {
            Notification initial = buildNotification("Preparing to build .bfepack...", 0, true);
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                startForeground(NOTIF_ID, initial, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC);
            } else {
                startForeground(NOTIF_ID, initial);
            }
            PowerManager power = getSystemService(PowerManager.class);
            wakeLock = power.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "BfePacker:Build");
            wakeLock.acquire();
            PackerState.reset("Starting Python runtime...");
            executor.execute(() -> runJob(swbf1, swbf2, outPath));
        } catch (RuntimeException e) {
            finishJob(false, "Could not start packaging: " + e.getMessage());
        }
        return START_NOT_STICKY;
    }

    @Override
    public void onTimeout(int startId, int fgsType) {
        interruption = "Android stopped packaging at the background time limit. Start the build again to retry.";
        PackerState.updateProgress(PackerState.getProgressPermille(), "Stopping packaging...");
        releaseWakeLock();
        stopForeground(STOP_FOREGROUND_DETACH);
        stopSelf();
    }

    @Override
    public void onDestroy() {
        if (wakeLock != null) {
            interruption = "Android stopped the packaging service. Start the build again to retry.";
            releaseWakeLock();
        }
        executor.shutdown();
        super.onDestroy();
    }

    private void releaseWakeLock() {
        if (wakeLock != null) {
            if (wakeLock.isHeld()) wakeLock.release();
            wakeLock = null;
        }
    }

    private void runJob(String swbf1, String swbf2, String outPath) {
        final int activeGames = ((swbf1 != null && !swbf1.trim().isEmpty()) ? 1 : 0)
                + ((swbf2 != null && !swbf2.trim().isEmpty()) ? 1 : 0);

        try {
            if (!Python.isStarted()) {
                Python.start(new AndroidPlatform(getApplicationContext()));
            }
            Python py = Python.getInstance();
            PyObject runner = py.getModule("android_runner");

            final int[] prepIndex = {0};
            final String[] lastFamily = {""};

            NativePacker.ProgressListener cb = new NativePacker.ProgressListener() {
                @Override
                public boolean isCancelled() {
                    return interruption != null;
                }

                @Override
                public void onPrepareProgress(String family, String label, String status, double fraction) {
                    if (!lastFamily[0].equals(family)) {
                        if (!lastFamily[0].isEmpty()) {
                            prepIndex[0]++;
                        }
                        lastFamily[0] = family;
                    }
                    double span = 800.0 / Math.max(1, activeGames);
                    int permille = (int) Math.round(prepIndex[0] * span + fraction * span);
                    String msg = "[" + family + "] " + label;
                    reportProgress(msg, permille);
                }

                @Override
                public void onProgress(String phase, String file, long done, long total) {
                    double frac = total > 0 ? (double) done / (double) total : 0.0;
                    int permille = 800 + (int) Math.round(frac * 200.0);
                    String msg = phase + (file.isEmpty() ? "" : ": " + file);
                    reportProgress(msg, permille);
                }

                @Override
                public void onLog(String line) {
                    PackerState.appendLog(line);
                }
            };

            File stagingDir = new File(getCacheDir(), "bfe-packer-stage");
            String summaryJson = runner.callAttr(
                    "build_pack",
                    swbf1 == null ? "" : swbf1,
                    swbf2 == null ? "" : swbf2,
                    stagingDir.getAbsolutePath(),
                    outPath,
                    cb
            ).toString();

            JSONObject obj = new JSONObject(summaryJson);
            long archiveBytes = obj.optLong("archiveBytes", 0L);
            int files = obj.optInt("files", 0);
            String doneMsg = String.format(
                    "Done! %d files (%.1f MB) -> %s",
                    files,
                    archiveBytes / (1024.0 * 1024.0),
                    outPath
            );
            main.post(() -> finishJob(true, doneMsg));
        } catch (Throwable t) {
            String err = t.getMessage() != null ? t.getMessage() : t.toString();
            main.post(() -> finishJob(false, interruption == null ? "Error: " + err : interruption));
        }
    }

    private void finishJob(boolean success, String message) {
        releaseWakeLock();
        PackerState.appendLog(message);
        PackerState.finish(success, message);
        try {
            showNotification(message, PackerState.getProgressPermille(), false);
        } finally {
            stopForeground(STOP_FOREGROUND_DETACH);
            stopSelf();
        }
    }

    private void reportProgress(String message, int permille) {
        if (interruption != null) return;
        PackerState.updateProgress(permille, message);
        long now = SystemClock.elapsedRealtime();
        if (now - lastProgressNotification >= 1000) {
            lastProgressNotification = now;
            showNotification(message, permille, true);
        }
    }

    private void ensureNotificationChannel() {
        NotificationManager nm = getSystemService(NotificationManager.class);
        if (nm == null) return;
        NotificationChannel ch = new NotificationChannel(
                CHANNEL_ID,
                "Building .bfepack",
                NotificationManager.IMPORTANCE_LOW
        );
        nm.createNotificationChannel(ch);
    }

    private Notification buildNotification(String text, int permille, boolean running) {
        Intent openIntent = new Intent(this, MainActivity.class);
        PendingIntent pi = PendingIntent.getActivity(
                this,
                0,
                openIntent,
                PendingIntent.FLAG_UPDATE_CURRENT | PendingIntent.FLAG_IMMUTABLE
        );
        return new NotificationCompat.Builder(this, CHANNEL_ID)
                .setSmallIcon(android.R.drawable.stat_sys_download)
                .setContentTitle("Battlefront Eternal Packer")
                .setContentText(text)
                .setStyle(new NotificationCompat.BigTextStyle().bigText(text))
                .setContentIntent(pi)
                .setOnlyAlertOnce(true)
                .setOngoing(running)
                .setAutoCancel(!running)
                .setProgress(running ? 1000 : 0, running ? Math.max(0, Math.min(1000, permille)) : 0,
                        running && permille == 0)
                .build();
    }

    private void showNotification(String text, int permille, boolean running) {
        NotificationManager nm = getSystemService(NotificationManager.class);
        if (nm != null) {
            nm.notify(NOTIF_ID, buildNotification(text, permille, running));
        }
    }
}
