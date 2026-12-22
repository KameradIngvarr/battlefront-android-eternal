package com.battlefront.eternal.packer;

public final class NativePacker {
    static {
        System.loadLibrary("bfe_packer");
    }

    private NativePacker() {}

    public interface ProgressListener {
        boolean isCancelled();
        void onPrepareProgress(String family, String label, String status, double fraction);
        void onProgress(String phase, String file, long done, long total);
        void onLog(String line);
    }

    public static native void nativeInitLogging();

    public static native String nativeRunScriptTool(String[] args);

    public static String runScriptToolList(java.util.List<String> args) {
        return nativeRunScriptTool(args.toArray(new String[0]));
    }

    public static native int nativeUpscaleHud(String commonDir, int scale);

    public static native String nativeDetectGame(String dirPath);

    public static native String nativeExportPack(
            String swbf1Dir,
            String swbf2Dir,
            String outPath,
            String toolsDir,
            ProgressListener listener
    );
}
