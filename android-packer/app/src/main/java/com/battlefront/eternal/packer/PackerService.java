package com.battlefront.eternal.packer;

import android.app.Notification;
import android.app.NotificationChannel;
import android.app.NotificationManager;
import android.app.PendingIntent;
import android.app.Service;
import android.content.Intent;
import android.content.pm.ServiceInfo;
import android.os.Build;
import android.os.IBinder;
import android.os.PowerManager;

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
    public int onStartCommand(Intent intent, int flags, int startId) {
        if (intent == null || PackerState.isRunning()) {
            return START_NOT_STICKY;
        }
        final String swbf1 = intent.getStringExtra(EXTRA_SWBF1);
        final String swbf2 = intent.getStringExtra(EXTRA_SWBF2);
        final String outPath = intent.getStringExtra(EXTRA_OUT);

        Notification initialNotif = buildNotification("Preparing to build .bfepack...", 0);
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            startForeground(NOTIF_ID, initialNotif, ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC);
        } else {
            startForeground(NOTIF_ID, initialNotif);
        }

        PackerState.reset("Starting Python runtime...");
        executor.execute(() -> runJob(swbf1, swbf2, outPath, startId));
        return START_NOT_STICKY;
    }

    private void runJob(String swbf1, String swbf2, String outPath, int startId) {
        PowerManager pm = (PowerManager) getSystemService(POWER_SERVICE);
        PowerManager.WakeLock wakeLock = null;
        if (pm != null) {
            wakeLock = pm.newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "BfePacker::BuildJob");
            wakeLock.acquire(4 * 60 * 60 * 1000L);
        }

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
                    PackerState.updateProgress(permille, msg);
                    updateNotification(msg, permille);
                }

                @Override
                public void onProgress(String phase, String file, long done, long total) {
                    double frac = total > 0 ? (double) done / (double) total : 0.0;
                    int permille = 800 + (int) Math.round(frac * 200.0);
                    String msg = phase + (file.isEmpty() ? "" : ": " + file);
                    PackerState.updateProgress(permille, msg);
                    updateNotification(msg, permille);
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
            PackerState.appendLog(doneMsg);
            PackerState.finish(true, doneMsg);
            updateNotification(doneMsg, 1000);
        } catch (Throwable t) {
            String err = t.getMessage() != null ? t.getMessage() : t.toString();
            PackerState.appendLog("ERROR: " + err);
            PackerState.finish(false, "Error: " + err);
            updateNotification("Failed to build .bfepack", PackerState.getProgressPermille());
        } finally {
            if (wakeLock != null && wakeLock.isHeld()) {
                wakeLock.release();
            }
            stopForeground(STOP_FOREGROUND_DETACH);
            stopSelf(startId);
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

    private Notification buildNotification(String text, int permille) {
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
                .setContentIntent(pi)
                .setOngoing(permille < 1000)
                .setProgress(1000, Math.max(0, Math.min(1000, permille)), permille == 0)
                .build();
    }

    private void updateNotification(String text, int permille) {
        NotificationManager nm = getSystemService(NotificationManager.class);
        if (nm != null) {
            nm.notify(NOTIF_ID, buildNotification(text, permille));
        }
    }
}
