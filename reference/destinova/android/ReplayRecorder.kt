package com.destinovacall.app

import android.content.ContentValues
import android.content.Context
import android.content.pm.PackageManager
import android.media.MediaCodec
import android.media.MediaExtractor
import android.media.MediaFormat
import android.media.MediaMuxer
import android.media.MediaScannerConnection
import android.net.Uri
import android.os.Build
import android.os.Environment
import android.os.ParcelFileDescriptor
import android.provider.MediaStore
import android.util.Log
import com.pedro.common.frame.MediaFrame
import com.pedro.library.base.recording.AsyncBaseRecordController
import com.pedro.library.base.recording.RecordController
import java.io.File
import java.io.FileDescriptor
import java.nio.ByteBuffer
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/// The replay buffer and the full-session recording on Android (the iPhone's is ios/Broadcast/ReplayBuffer.swift),
/// fed the stream's own encoded video and sound (StreamService.kt), so nothing is encoded twice.
///  * Replay buffer: the last [seconds] are kept on the phone's storage as short movies that each start on a
///    keyframe (about every 4 s). Save Replay joins them into one video without re-encoding; it may start up to one
///    piece earlier than asked, never on a half frame. Unsaved pieces are deleted when capture stops.
///  * Full recording: the whole session, written straight into the video it becomes, published when capture ends.
/// Videos go to Movies/Destinova (the Gallery and Files both show it).
class ReplayRecorder(
    private val context: Context,
    val seconds: Int,
    val full: Boolean,
    private val bitrate: Int,
    private val onNote: (String, Boolean) -> Unit,
) : AsyncBaseRecordController() {
    private class Part(val file: File, val start: Long, val end: Long) {
        // Accessed under lock. Several overlapping saves can read the same piece.
        var readers = 0
        var expired = false
    }

    private val ring = File(context.filesDir, "ReplayCache")
    private val lock = Object()
    // Both live writes run under lock. MediaMuxer consumes this metadata synchronously.
    // Background replay exports each own a separate BufferInfo.
    private val sampleInfo = MediaCodec.BufferInfo()
    private val parts = ArrayList<Part>()
    private var videoFormat: MediaFormat? = null
    private var audioFormat: MediaFormat? = null
    private var keyRequest: RecordController.RequestKeyFrame? = null

    // The piece being written now.
    private var muxer: MediaMuxer? = null
    private var file: File? = null
    private var start = -1L
    private var latest = -1L
    private var videoTrack = -1
    private var audioTrack = -1
    private var serial = 0
    private var askedKey = false

    // The full recording.
    private var fullOut: VideoFile? = null
    private var fullMuxer: MediaMuxer? = null
    private var fullStart = -1L
    private var fullVideo = -1
    private var fullAudio = -1
    private var fullFailed = false

    @Volatile private var saveAsked = false
    @Volatile private var stopped = false
    @Volatile var failed = false
        private set
    @Volatile var saving = 0
        private set

    /// How much the replay holds now, in seconds.
    val buffered: Int
        get() = synchronized(lock) {
            val first = parts.firstOrNull()?.start ?: start
            if (first < 0 || latest < 0) 0 else ((latest - first) / 1_000_000).toInt().coerceIn(0, seconds)
        }

    /// Save Replay: joins what's buffered into a video, in the background. False when there's nothing yet.
    fun save(): Boolean {
        if (seconds == 0 || stopped || failed) return false
        if (buffered < 1) return false
        saveAsked = true
        return true
    }

    override fun setRequestKeyFrame(requestKeyFrame: RecordController.RequestKeyFrame?) {
        super.setRequestKeyFrame(requestKeyFrame)
        keyRequest = requestKeyFrame
    }

    override fun startRecordImp(path: String, listener: RecordController.Listener?, tracks: RecordController.RecordTracks) {
        ring.deleteRecursively()
        if (seconds > 0 && !ring.mkdirs()) {
            fail("Storage unavailable")
        } else if (seconds > 0 && ring.usableSpace < (bitrate + 160_000L) / 8 * (seconds + 10) + 200_000_000L) {
            fail("Not enough free storage for a ${if (seconds < 60) "$seconds s" else "${seconds / 60} min"} replay.")
        }
        if (full) {
            try {
                fullOut = VideoFile.create(context, "Destinova recording")
            } catch (e: Exception) {
                Log.w(TAG, "Full recording", e)
                fullFailed = true
                onNote("The full recording couldn’t be started: ${e.message}", true)
            }
        }
        onNote("Preparing video", false)
    }

    override fun startRecordImp(fd: FileDescriptor, listener: RecordController.Listener?, tracks: RecordController.RecordTracks) =
        throw UnsupportedOperationException()

    override fun setVideoFormat(videoFormat: MediaFormat) {
        this.videoFormat = videoFormat
    }

    override fun setAudioFormat(audioFormat: MediaFormat) {
        this.audioFormat = audioFormat
    }

    override fun resetFormats() {
        videoFormat = null
        audioFormat = null
    }

    override suspend fun onWriteFrame(frame: MediaFrame) {
        synchronized(lock) {
            if (stopped) return
            val video = frame.type == MediaFrame.Type.VIDEO
            val key = video && (frame.info.isKeyFrame || isKeyFrame(frame.data))
            val ts = frame.info.timestamp
            if (video && videoFormat == null) return
            if (audioFormat == null) return
            writeFull(frame, video, key, ts)
            if (seconds == 0 || failed) return
            if (saveAsked && video) {
                saveAsked = false
                closePiece()
                startSave()
            }
            if (video && (key && (muxer == null || ts - start >= PIECE_US))) {
                closePiece()
                openPiece(ts)
            } else if (video && muxer == null && !askedKey) {
                // Starting (or right after a save): the next keyframe opens a piece.
                askedKey = true
                keyRequest?.onRequestKeyFrame()
            }
            val m = muxer ?: return
            if (ts < start) return
            try {
                writeSample(m, if (video) videoTrack else audioTrack, frame, ts - start)
                if (video) latest = ts
            } catch (e: Exception) {
                Log.w(TAG, "Replay write", e)
                fail("Storage couldn’t keep up. The replay buffer stopped.")
            }
        }
    }

    private fun writeSample(m: MediaMuxer, track: Int, frame: MediaFrame, timeUs: Long) {
        val info = frame.info
        sampleInfo.set(info.offset, info.size, timeUs, info.flags)
        m.writeSampleData(track, frame.data, sampleInfo)
    }

    private fun writeFull(frame: MediaFrame, video: Boolean, key: Boolean, ts: Long) {
        val out = fullOut ?: return
        if (fullFailed) return
        try {
            if (fullMuxer == null) {
                if (!key) return
                val m = out.muxer()
                fullVideo = m.addTrack(videoFormat!!)
                fullAudio = m.addTrack(audioFormat!!)
                m.start()
                fullMuxer = m
                fullStart = ts
                onNote(if (seconds > 0) "Replay buffer and full recording on" else "Recording the full session", false)
            }
            if (ts < fullStart) return
            writeSample(fullMuxer!!, if (video) fullVideo else fullAudio, frame, ts - fullStart)
        } catch (e: Exception) {
            Log.w(TAG, "Full recording write", e)
            fullFailed = true
            onNote("The full recording stopped: storage couldn’t keep up.", true)
        }
    }

    private fun openPiece(ts: Long) {
        val f = File(ring, "part-${serial++}.mp4")
        try {
            val m = MediaMuxer(f.path, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)
            videoTrack = m.addTrack(videoFormat!!)
            audioTrack = m.addTrack(audioFormat!!)
            m.start()
            muxer = m
            file = f
            start = ts
            askedKey = false
            if (parts.isEmpty() && fullMuxer == null) onNote("Replay buffer on", false)
        } catch (e: Exception) {
            Log.w(TAG, "Replay piece", e)
            f.delete()
            fail("Storage unavailable")
        }
    }

    private fun closePiece() {
        val m = muxer ?: return
        val f = file!!
        muxer = null
        file = null
        val ok = try {
            m.stop()
            true
        } catch (e: Exception) {
            false
        } finally {
            try { m.release() } catch (_: Exception) {}
        }
        if (!ok || latest <= start) {
            f.delete()
            return
        }
        parts.add(Part(f, start, latest))
        val end = latest
        while (parts.size > 1 && parts.first().end <= end - seconds * 1_000_000L) {
            val old = parts.removeAt(0)
            old.expired = true
            if (old.readers == 0) old.file.delete()
        }
    }

    private fun startSave() {
        val chosen = parts.toList()
        if (chosen.isEmpty()) return
        for (part in chosen) part.readers++
        saving++
        onNote("Saving replay…", false)
        val video = videoFormat!!
        val audio = audioFormat!!
        Thread({
            val result = try {
                join(chosen, video, audio)
            } catch (e: Exception) {
                Log.w(TAG, "Saving the replay", e)
                null
            }
            synchronized(lock) {
                saving--
                for (part in chosen) {
                    part.readers--
                    if (part.expired && part.readers == 0) part.file.delete()
                }
                if (stopped && saving == 0) ring.deleteRecursively()
            }
            if (result != null) onNote("Replay saved to $result", false)
            else onNote("The replay couldn’t be saved.", false)
        }, "Replay save").start()
    }

    /// Joins the pieces into one video in Movies/Destinova (no re-encoding). Answers where it went.
    private fun join(chosen: List<Part>, videoFormat: MediaFormat, audioFormat: MediaFormat): String {
        val out = VideoFile.create(context, "Destinova replay")
        try {
            val m = out.muxer()
            try {
                writeReplay(m, chosen, videoFormat, audioFormat)
            } finally {
                m.release()
            }
            return out.publish()
        } catch (e: Exception) {
            out.discard()
            throw e
        }
    }

    private fun writeReplay(m: MediaMuxer, chosen: List<Part>, videoFormat: MediaFormat, audioFormat: MediaFormat) {
        val v = m.addTrack(videoFormat)
        val a = m.addTrack(audioFormat)
        m.start()
        // Before Android 9 the extractor cannot tell us how big the next
        // sample is. Keep the original reservation on those devices.
        val limit = 8 * 1024 * 1024
        var buffer = ByteBuffer.allocateDirect(if (Build.VERSION.SDK_INT >= 28) 256 * 1024 else limit)
        val info = MediaCodec.BufferInfo()
        val base = chosen.first().start
        var lastVideo = -1L
        var lastAudio = -1L
        for (part in chosen) {
            val ex = MediaExtractor()
            try {
                ex.setDataSource(part.file.path)
                val map = HashMap<Int, Int>()
                for (i in 0 until ex.trackCount) {
                    val mime = ex.getTrackFormat(i).getString(MediaFormat.KEY_MIME) ?: continue
                    map[i] = if (mime.startsWith("video/")) v else if (mime.startsWith("audio/")) a else continue
                    ex.selectTrack(i)
                }
                while (true) {
                    if (Build.VERSION.SDK_INT >= 28 && buffer.capacity() < limit) {
                        val needed = ex.sampleSize
                        if (needed > buffer.capacity()) {
                            var capacity = buffer.capacity()
                            while (capacity < needed && capacity < limit) capacity *= 2
                            buffer = ByteBuffer.allocateDirect(capacity)
                        }
                    }
                    val size = ex.readSampleData(buffer, 0)
                    if (size < 0) break
                    val track = map[ex.sampleTrackIndex]
                    val time = part.start - base + ex.sampleTime
                    if (track != null) {
                        val last = if (track == v) lastVideo else lastAudio
                        if (time > last) {
                            val flags = if (ex.sampleFlags and MediaExtractor.SAMPLE_FLAG_SYNC != 0) MediaCodec.BUFFER_FLAG_KEY_FRAME else 0
                            info.set(0, size, time, flags)
                            m.writeSampleData(track, buffer, info)
                            if (track == v) lastVideo = time else lastAudio = time
                        }
                    }
                    ex.advance()
                }
            } finally {
                ex.release()
            }
        }
        m.stop()
    }

    private fun fail(text: String) {
        failed = true
        try { muxer?.release() } catch (_: Exception) {}
        muxer = null
        onNote(text, true)
    }

    override fun stopRecordImp() {
        synchronized(lock) {
            stopped = true
            try { muxer?.release() } catch (_: Exception) {}
            muxer = null
            parts.clear()
            if (saving == 0) ring.deleteRecursively()
        }
        val out = fullOut ?: return
        fullOut = null
        val m = fullMuxer
        fullMuxer = null
        if (m == null) {
            out.discard()
            return
        }
        // Finishing the video can take a moment for a long session: off the caller's thread.
        Thread({
            val where = try {
                m.stop()
                m.release()
                out.publish()
            } catch (e: Exception) {
                Log.w(TAG, "Finishing the full recording", e)
                try { m.release() } catch (_: Exception) {}
                out.discard()
                null
            }
            if (where != null) onNote("Full recording saved to $where", false)
            else onNote("The full recording couldn’t be saved.", true)
        }, "Full recording").start()
    }

    /// A video being written into Movies/Destinova: a hidden MediaStore entry until [publish] (Android 10 and newer),
    /// else a file there (or in the app's own Movies folder without the storage permission).
    class VideoFile private constructor(
        private val context: Context,
        private val uri: Uri?,
        private val file: File?,
        private val label: String,
    ) {
        private var fd: ParcelFileDescriptor? = null

        fun muxer(): MediaMuxer {
            if (uri == null) return MediaMuxer(file!!.path, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)
            val opened = context.contentResolver.openFileDescriptor(uri, "rw") ?: throw IllegalStateException("No file")
            fd = opened
            return MediaMuxer(opened.fileDescriptor, MediaMuxer.OutputFormat.MUXER_OUTPUT_MPEG_4)
        }

        fun publish(): String {
            try { fd?.close() } catch (_: Exception) {}
            if (uri != null && Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                context.contentResolver.update(uri, ContentValues().apply { put(MediaStore.Video.Media.IS_PENDING, 0) }, null, null)
            } else if (file != null) {
                MediaScannerConnection.scanFile(context, arrayOf(file.path), arrayOf("video/mp4"), null)
            }
            return label
        }

        fun discard() {
            try { fd?.close() } catch (_: Exception) {}
            try {
                if (uri != null) context.contentResolver.delete(uri, null, null)
                file?.delete()
            } catch (_: Exception) {}
        }

        companion object {
            fun create(context: Context, title: String): VideoFile {
                val name = "$title ${SimpleDateFormat("yyyy-MM-dd HH.mm.ss", Locale.US).format(Date())}.mp4"
                if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
                    val values = ContentValues().apply {
                        put(MediaStore.Video.Media.DISPLAY_NAME, name)
                        put(MediaStore.Video.Media.MIME_TYPE, "video/mp4")
                        put(MediaStore.Video.Media.RELATIVE_PATH, "${Environment.DIRECTORY_MOVIES}/Destinova")
                        put(MediaStore.Video.Media.IS_PENDING, 1)
                    }
                    val uri = context.contentResolver.insert(MediaStore.Video.Media.EXTERNAL_CONTENT_URI, values)
                        ?: throw IllegalStateException("Android didn't make the video")
                    return VideoFile(context, uri, null, "Gallery → Movies/Destinova")
                }
                val allowed = context.checkSelfPermission(android.Manifest.permission.WRITE_EXTERNAL_STORAGE) ==
                    PackageManager.PERMISSION_GRANTED
                @Suppress("DEPRECATION")
                val dir = if (allowed) File(Environment.getExternalStoragePublicDirectory(Environment.DIRECTORY_MOVIES), "Destinova")
                else File(context.getExternalFilesDir(Environment.DIRECTORY_MOVIES), "Destinova")
                dir.mkdirs()
                return VideoFile(context, null, File(dir, name), if (allowed) "Gallery → Movies/Destinova" else dir.path)
            }
        }
    }

    companion object {
        private const val TAG = "ReplayRecorder"
        private const val PIECE_US = 4_000_000L
    }
}
