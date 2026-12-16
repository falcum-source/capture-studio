package com.destinovacall.app

import android.content.Context
import android.opengl.GLES20
import android.opengl.Matrix
import com.pedro.encoder.input.gl.render.BaseRenderOffScreen
import com.pedro.encoder.input.gl.render.filters.BaseFilterRender
import com.pedro.encoder.utils.gl.GlUtil
import java.nio.ByteBuffer
import java.nio.ByteOrder

/**
 * The captured screen as a source of the scene (lib/stream_overlay.dart): the whole fitted screen, shrunk and moved
 * into its place, black around it. Comes first, so webcams and the layout are drawn over it.
 */
class ScreenPlaceFilter : BaseFilterRender() {
    // x, y, width, height as parts of the picture, from the top left (as the filters' textures are).
    @Volatile private var place = floatArrayOf(0f, 0f, 1f, 1f)

    private var program = -1
    private var aPosition = -1
    private var aTexture = -1
    private var uMVPMatrix = -1
    private var uSTMatrix = -1
    private var uSampler = -1
    private var uRect = -1

    init {
        val square = floatArrayOf(
            -1f, -1f, 0f, 0f, 0f,
            1f, -1f, 0f, 1f, 0f,
            -1f, 1f, 0f, 0f, 1f,
            1f, 1f, 0f, 1f, 1f,
        )
        squareVertex = ByteBuffer.allocateDirect(square.size * BaseRenderOffScreen.FLOAT_SIZE_BYTES)
            .order(ByteOrder.nativeOrder()).asFloatBuffer()
        squareVertex.put(square).position(0)
        Matrix.setIdentityM(MVPMatrix, 0)
        Matrix.setIdentityM(STMatrix, 0)
    }

    /** [rect]: x, y, width, height in pixels from the top left of a [width] × [height] picture; empty hides it. */
    fun place(rect: List<Int>, width: Int, height: Int) {
        place = if (rect.size < 4 || rect[2] <= 0 || rect[3] <= 0) {
            floatArrayOf(2f, 2f, 1f, 1f) // off the picture: all black
        } else {
            floatArrayOf(
                rect[0].toFloat() / width, rect[1].toFloat() / height,
                rect[2].toFloat() / width, rect[3].toFloat() / height,
            )
        }
    }

    override fun initGlFilter(context: Context) {
        program = GlUtil.createProgram(VERTEX, FRAGMENT)
        aPosition = GLES20.glGetAttribLocation(program, "aPosition")
        aTexture = GLES20.glGetAttribLocation(program, "aTextureCoord")
        uMVPMatrix = GLES20.glGetUniformLocation(program, "uMVPMatrix")
        uSTMatrix = GLES20.glGetUniformLocation(program, "uSTMatrix")
        uSampler = GLES20.glGetUniformLocation(program, "uSampler")
        uRect = GLES20.glGetUniformLocation(program, "uRect")
    }

    override fun drawFilter() {
        GLES20.glUseProgram(program)
        squareVertex.position(BaseRenderOffScreen.SQUARE_VERTEX_DATA_POS_OFFSET)
        GLES20.glVertexAttribPointer(aPosition, 3, GLES20.GL_FLOAT, false,
            BaseRenderOffScreen.SQUARE_VERTEX_DATA_STRIDE_BYTES, squareVertex)
        GLES20.glEnableVertexAttribArray(aPosition)
        squareVertex.position(BaseRenderOffScreen.SQUARE_VERTEX_DATA_UV_OFFSET)
        GLES20.glVertexAttribPointer(aTexture, 2, GLES20.GL_FLOAT, false,
            BaseRenderOffScreen.SQUARE_VERTEX_DATA_STRIDE_BYTES, squareVertex)
        GLES20.glEnableVertexAttribArray(aTexture)
        GLES20.glUniformMatrix4fv(uMVPMatrix, 1, false, MVPMatrix, 0)
        GLES20.glUniformMatrix4fv(uSTMatrix, 1, false, STMatrix, 0)
        val r = place
        GLES20.glUniform4f(uRect, r[0], r[1], r[2], r[3])
        GLES20.glUniform1i(uSampler, 0)
        GLES20.glActiveTexture(GLES20.GL_TEXTURE0)
        GLES20.glBindTexture(GLES20.GL_TEXTURE_2D, previousTexId)
    }

    override fun disableResources() {
        GlUtil.disableResources(aTexture, aPosition)
    }

    override fun release() {
        GLES20.glDeleteProgram(program)
    }

    private companion object {
        const val VERTEX = """
attribute vec4 aPosition;
attribute vec4 aTextureCoord;
uniform mat4 uMVPMatrix;
uniform mat4 uSTMatrix;
varying vec2 vTextureCoord;
void main() {
  gl_Position = uMVPMatrix * aPosition;
  vTextureCoord = (uSTMatrix * aTextureCoord).xy;
}
"""
        const val FRAGMENT = """
precision mediump float;
uniform sampler2D uSampler;
uniform vec4 uRect;
varying vec2 vTextureCoord;
void main() {
  vec2 p = (vTextureCoord - uRect.xy) / uRect.zw;
  if (p.x < 0.0 || p.x > 1.0 || p.y < 0.0 || p.y > 1.0) {
    gl_FragColor = vec4(0.0, 0.0, 0.0, 1.0);
  } else {
    gl_FragColor = texture2D(uSampler, p);
  }
}
"""
    }
}
