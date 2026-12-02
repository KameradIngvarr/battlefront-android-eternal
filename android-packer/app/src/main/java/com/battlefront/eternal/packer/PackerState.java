package com.battlefront.eternal.packer;

import java.util.ArrayDeque;

public final class PackerState {
    public interface Listener {
        void onStateChanged();
    }

    private static final int MAX_LOG_LINES = 250;
    private static final Object LOCK = new Object();
    private static boolean running = false;
    private static int progressPermille = 0;
    private static String statusText = "Ready to build .bfepack";
    private static final ArrayDeque<String> logs = new ArrayDeque<>(MAX_LOG_LINES);
    private static Listener listener;

    private PackerState() {}

    public static void setListener(Listener l) {
        synchronized (LOCK) {
            listener = l;
        }
    }

    public static void reset(String initialStatus) {
        synchronized (LOCK) {
            running = true;
            progressPermille = 0;
            statusText = initialStatus;
            logs.clear();
        }
        notifyListener();
    }

    public static void updateProgress(int permille, String status) {
        synchronized (LOCK) {
            progressPermille = Math.max(0, Math.min(1000, permille));
            statusText = status;
        }
        notifyListener();
    }

    public static void appendLog(String line) {
        if (line == null || line.isEmpty()) return;
        synchronized (LOCK) {
            if (logs.size() >= MAX_LOG_LINES) {
                logs.removeFirst();
            }
            logs.addLast(line);
        }
        notifyListener();
    }

    public static void finish(boolean success, String status) {
        synchronized (LOCK) {
            running = false;
            if (success) {
                progressPermille = 1000;
            }
            statusText = status;
        }
        notifyListener();
    }

    public static boolean isRunning() {
        synchronized (LOCK) {
            return running;
        }
    }

    public static int getProgressPermille() {
        synchronized (LOCK) {
            return progressPermille;
        }
    }

    public static String getStatusText() {
        synchronized (LOCK) {
            return statusText;
        }
    }

    public static String getLogsText() {
        synchronized (LOCK) {
            StringBuilder sb = new StringBuilder();
            for (String s : logs) {
                sb.append(s).append('\n');
            }
            return sb.toString();
        }
    }

    private static void notifyListener() {
        Listener l;
        synchronized (LOCK) {
            l = listener;
        }
        if (l != null) {
            l.onStateChanged();
        }
    }
}
