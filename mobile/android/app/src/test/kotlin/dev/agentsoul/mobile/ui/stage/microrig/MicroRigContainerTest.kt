package dev.agentsoul.mobile.ui.stage.microrig

import org.junit.Assert.assertArrayEquals
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.ByteArrayOutputStream
import java.io.File
import java.util.zip.CRC32

/**
 * `.microrig` 容器解包与清单解析（对照电脑端 micro_motion.rs 第 338–515 行与 tools/pack-microrig.py）。
 * 真实资源读 `src/main/assets/stage/abyssal-biolume.microrig`（Gradle 单测的工作目录是 app 模块目录）。
 */
class MicroRigContainerTest {

    // ---------------- 真实资源 ----------------

    private val realAsset = File("src/main/assets/stage/abyssal-biolume.microrig")

    @Test
    fun realAsset_blobsAndManifest() {
        assertTrue("找不到资源：${realAsset.absolutePath}", realAsset.isFile)
        val bytes = realAsset.readBytes()
        assertEquals(1_492_956, bytes.size)
        val u = MicroRigContainer.unpack(bytes)

        val names = listOf(
            "master.png",
            "roi_cheek_blush.png", "roi_eye_closed.png", "roi_eye_half.png", "roi_eye_smile.png",
            "roi_mouth_half.png", "roi_mouth_open.png", "roi_mouth_smile.png",
            "spring_ahoge.png", "spring_hair_back_wave_l.png", "spring_hair_back_wave_r.png", "spring_whale_tail.png",
        )
        assertEquals(12, u.blobs.size)
        assertEquals(names, u.blobs.keys.toList()) // 打包脚本按名字排序写入，解包保持原顺序
        for ((name, data) in u.blobs) assertTrue("$name 应为 PNG", isPng(data))
        assertEquals(990_744, u.blobs.getValue("master.png").size)
        assertEquals(896 to 1200, pngSize(u.blobs.getValue("master.png")))

        val m = u.manifest
        assertEquals(2L, m.schemaVersion)
        assertEquals("abyssal-biolume", m.id)
        assertEquals("大肥鱼 · 深海鲸歌 (公版活体)", m.name)
        assertEquals(896L, m.canvasWidth)
        assertEquals(1200L, m.canvasHeight)
        assertEquals("master.png", m.masterImage)
        assertEquals(0.0056f, m.breathAmpY, 1e-7f)
        assertEquals(0.0068f, m.breathAmpX, 1e-7f)
        assertEquals(3.5f, m.breathPeriodSec, 1e-6f)
        assertEquals(Vec2(14f, 9f), m.parallaxPx)

        // 贴片 7 个
        assertEquals(
            listOf("eye_closed", "eye_smile", "eye_half", "mouth_open", "mouth_half", "mouth_smile", "cheek_blush"),
            m.roiPatches.map { it.id },
        )
        assertEquals(
            listOf(
                RoiPatchRole.EyeClosed, RoiPatchRole.EyeSmile, RoiPatchRole.EyeHalf, RoiPatchRole.MouthOpen,
                RoiPatchRole.MouthHalf, RoiPatchRole.MouthSmile, RoiPatchRole.CheekBlush,
            ),
            m.roiPatches.map { it.role },
        )
        val eyeClosed = m.roiPatches[0]
        assertEquals("roi_eye_closed.png", eyeClosed.image)
        assertEquals(RectPx(314, 144, 166, 98), eyeClosed.rectPx)
        assertEquals(0.03f, eyeClosed.featherUv, 1e-6f)
        assertEquals(6, eyeClosed.zOrder)
        assertEquals(Vec2(0f, 0f), eyeClosed.gazeShiftPx)
        assertEquals(RectPx(336, 206, 134, 48), m.roiPatches[6].rectPx)
        assertEquals(0.04f, m.roiPatches[6].featherUv, 1e-6f)

        // 挂件 4 个
        assertEquals(listOf("ahoge", "whale_tail", "hair_back_wave_l", "hair_back_wave_r"), m.springAppendages.map { it.id })
        val tail = m.springAppendages[1]
        assertEquals("spring_whale_tail.png", tail.image)
        assertEquals(RectPx(480, 775, 358, 347), tail.rectPx)
        assertEquals(Vec2(558f, 818f), tail.pivotPx)
        assertEquals(Vec2(0.68f, 0.73f), tail.tipDir)
        assertEquals(1.65f, tail.freqHz, 1e-6f)
        assertEquals(0.3f, tail.dampingRatio, 1e-6f)
        assertEquals(9.0f, tail.windAmpDeg, 1e-6f)
        assertEquals(1.22f, tail.parallaxScale, 1e-6f)
        assertEquals(-2, tail.zOrder)
        assertEquals(Vec2(-0.25f, -0.97f), m.springAppendages[0].tipDir)

        // 点击区 4 个
        assertEquals(listOf("head_pat", "cheek_poke", "whale_tail_tap", "shoulder_tap"), m.hitRegions.map { it.id })
        val pat = m.hitRegions[0]
        assertEquals("呆毛轻抚", pat.label)
        assertEquals(0.30f, pat.x0, 1e-6f)
        assertEquals(0.01f, pat.y0, 1e-6f)
        assertEquals(0.62f, pat.x1, 1e-6f)
        assertEquals(0.14f, pat.y1, 1e-6f)
        assertEquals("shy_fidget", pat.motionId)
        assertEquals(listOf("呜哇，呆毛翘起来啦！深海信号满格！", "摸头充电完成，随时可以下潜巡航！"), pat.whispers)
        assertEquals(listOf("shy_fidget", "wink_playful", "happy_cheer", "wave_hello"), m.hitRegions.map { it.motionId })
        assertTrue(m.poseVariants.isEmpty())

        // 引用的图都在；贴片、挂件图与清单矩形同尺寸（不用拉伸）
        MicroRigContainer.requireReferencedBlobs(m, u.blobs.keys)
        for (p in m.roiPatches) assertEquals(p.id, p.rectPx.w.toInt() to p.rectPx.h.toInt(), pngSize(u.blobs.getValue(p.image)))
        for (a in m.springAppendages) assertEquals(a.id, a.rectPx.w.toInt() to a.rectPx.h.toInt(), pngSize(u.blobs.getValue(a.image)))

        // 叠放次序：贴片按 (z_order, 角色次序)；挂件按 z_order，同 z 保持清单顺序
        assertEquals(
            listOf("cheek_blush", "eye_half", "eye_closed", "eye_smile", "mouth_half", "mouth_smile", "mouth_open"),
            MicroRigMotion.sortedLayers(m).map { it.id },
        )
        assertEquals(
            listOf("whale_tail", "ahoge", "hair_back_wave_l", "hair_back_wave_r"),
            MicroRigMotion.sortedAppendages(m).map { it.id },
        )
        // 1200 高不缩小解码；Studio 兼容不改已有 id 与点击区
        assertEquals(1, MicroRigContainer.decodeSampleFor(1200))
        val n = m.normalizeStudioCompat(MicroRigContainer.fallbackIdFor("stage/abyssal-biolume.microrig"))
        assertEquals(m, n)
    }

    // ---------------- 构造容器 ----------------

    private class Blob(
        val name: ByteArray,
        val data: ByteArray,
        val nameLen: Int = name.size,
        val declaredLen: Long = data.size.toLong(),
        val crc: Long = crcOf(data),
    )

    private fun blob(name: String, data: ByteArray = byteArrayOf(1, 2, 3)) = Blob(name.toByteArray(Charsets.UTF_8), data)

    private fun goodBlobs() = listOf(
        blob("master.png", byteArrayOf(1, 2, 3)),
        blob("roi/e.png", byteArrayOf(4, 5)),
        blob("s.png", byteArrayOf(6)),
    )

    private fun build(
        manifest: ByteArray = GOOD_MANIFEST.toByteArray(Charsets.UTF_8),
        blobs: List<Blob> = goodBlobs(),
        magic: String = "MICRORIG",
        version: Int = 1,
        count: Int = blobs.size,
        manifestLen: Long = manifest.size.toLong(),
        manifestCrc: Long = crcOf(manifest),
    ): ByteArray {
        val out = ByteArrayOutputStream()
        out.write(magic.toByteArray(Charsets.US_ASCII))
        out.write(le16(version))
        out.write(le16(count))
        out.write(le32(manifestLen))
        out.write(le32(manifestCrc))
        out.write(manifest)
        for (b in blobs) {
            out.write(le16(b.nameLen))
            out.write(b.name)
            out.write(le32(b.declaredLen))
            out.write(le32(b.crc))
            out.write(b.data)
        }
        return out.toByteArray()
    }

    private fun manifestOnly(json: String) =
        build(manifest = json.toByteArray(Charsets.UTF_8), blobs = emptyList())

    private fun rejects(fragment: String, block: () -> Unit) {
        val e = assertThrows(MicroRigFormatException::class.java) { block() }
        assertTrue("报错「${e.message}」里应有「$fragment」", e.message.orEmpty().contains(fragment))
    }

    private fun unpack(bytes: ByteArray) = MicroRigContainer.unpack(bytes)

    // ---------------- 合法容器 ----------------

    @Test
    fun goodContainer_unpacks() {
        val u = unpack(build())
        assertEquals(listOf("master.png", "roi/e.png", "s.png"), u.blobs.keys.toList())
        assertArrayEquals(byteArrayOf(1, 2, 3), u.blobs["master.png"])
        assertArrayEquals(byteArrayOf(4, 5), u.blobs["roi/e.png"])
        assertEquals("t", u.manifest.id)
        assertEquals(RectPx(1, 2, 3, 4), u.manifest.roiPatches[0].rectPx)
        // 重名的块后者覆盖前者（同电脑端 HashMap::insert）
        val dup = unpack(build(blobs = listOf(blob("a.png", byteArrayOf(1)), blob("a.png", byteArrayOf(2)))))
        assertEquals(1, dup.blobs.size)
        assertArrayEquals(byteArrayOf(2), dup.blobs["a.png"])
        // 末尾多出的字节不管（同电脑端运行时；只有 Python 打包脚本查）
        unpack(build() + byteArrayOf(9, 9, 9))
        // 0 个块也行
        assertTrue(unpack(manifestOnly("{}")).blobs.isEmpty())
    }

    // ---------------- 头 ----------------

    @Test
    fun header_lengthAndMagic() {
        rejects("无效的 .microrig 容器头") { unpack(ByteArray(0)) }
        rejects("无效的 .microrig 容器头") { unpack(build().copyOf(19)) }
        rejects("无效的 .microrig 容器头") { unpack(build(magic = "MICRORIX")) }
        rejects("无效的 .microrig 容器头") { unpack(build(magic = "microrig")) }
    }

    @Test
    fun header_version() {
        rejects("不支持的 .microrig 容器版本: 2") { unpack(build(version = 2)) }
        rejects("不支持的 .microrig 容器版本: 0") { unpack(build(version = 0)) }
    }

    @Test
    fun header_blobCountLimit() {
        rejects("容器图像块数量超过安全上限 (1025 > 1024)") { unpack(build(count = 1025)) }
        rejects("容器图像块数量超过安全上限 (65535 > 1024)") { unpack(build(count = 65535)) }
        // 1024 本身不超限：过了上限检查，读到第 4 块才因截断失败
        rejects("图像块 #3 名称长度截断") { unpack(build(count = 1024)) }
    }

    @Test
    fun header_manifestLength() {
        rejects("容器清单长度非法") { unpack(build(manifestLen = 0)) }
        rejects("容器清单长度非法") { unpack(build(manifestLen = MAX_MANIFEST_JSON_BYTES + 1)) }
        rejects("容器清单长度非法") { unpack(build(manifestLen = 0xFFFF_FFFFL)) }
        // 清单长度超出文件末尾
        val json = GOOD_MANIFEST.toByteArray(Charsets.UTF_8)
        rejects("容器清单数据截断") { unpack(build(blobs = emptyList(), manifestLen = json.size + 1L)) }
        rejects("容器清单数据截断") { unpack(build().copyOf(20 + json.size - 1)) }
    }

    // ---------------- 清单 ----------------

    @Test
    fun manifest_crcAndJson() {
        val json = GOOD_MANIFEST.toByteArray(Charsets.UTF_8)
        rejects("容器清单 CRC32 校验失败") { unpack(build(manifestCrc = crcOf(json) xor 1L)) }
        rejects("解析容器清单 JSON 失败") { unpack(manifestOnly("{oops")) }
        rejects("解析容器清单 JSON 失败") { unpack(manifestOnly("[1, 2]")) }
        // 清单不是合法 UTF-8
        rejects("解析容器清单 JSON 失败") {
            unpack(build(manifest = byteArrayOf(0x7B, 0xFF.toByte(), 0x7D), blobs = emptyList()))
        }
    }

    @Test
    fun manifest_assetPathsAreChecked() {
        rejects("非法片段") { unpack(manifestOnly("""{"master_image":"../m.png"}""")) }
        rejects("禁止绝对路径") {
            unpack(manifestOnly("""{"roi_patches":[{"id":"e","role":"eye_closed","image":"/abs.png","rect_px":[0,0,1,1]}]}"""))
        }
        rejects("非法字符") {
            unpack(manifestOnly("""{"spring_appendages":[{"id":"s","image":"D:x.png","rect_px":[0,0,1,1],"pivot_px":[0,0]}]}"""))
        }
        rejects("非法片段") {
            unpack(manifestOnly("""{"pose_variants":[{"id":"p","action":"happy","image":"a\\..\\b.png"}]}"""))
        }
        rejects("非法片段") {
            unpack(manifestOnly("""{"pose_variants":[{"id":"p","action":"happy","image":"p.png","enter_clip":{"frames":["clips//f.png"]}}]}"""))
        }
        rejects("路径长度") {
            unpack(manifestOnly("""{"pose_variants":[{"id":"p","action":"happy","image":"p.png","exit_clip":{"frames":[""]}}]}"""))
        }
        // 宽高为 0 的贴片照样查路径（同电脑端 validate_manifest_asset_paths）
        rejects("非法片段") {
            unpack(manifestOnly("""{"roi_patches":[{"id":"e","role":"eye_closed","image":"../e.png","rect_px":[0,0,0,0]}]}"""))
        }
    }

    // ---------------- 图像块 ----------------

    @Test
    fun blob_truncatedMetadata() {
        val good = build()
        val afterManifest = 20 + GOOD_MANIFEST.toByteArray(Charsets.UTF_8).size
        rejects("图像块 #0 名称长度截断") { unpack(good.copyOf(afterManifest + 1)) }
        rejects("图像块 #0 元数据截断") { unpack(good.copyOf(afterManifest + 2 + 10 + 7)) }
        rejects("图像块 #0 元数据截断") {
            unpack(build(blobs = listOf(Blob("a.png".toByteArray(), byteArrayOf(1, 2, 3), nameLen = 200))))
        }
    }

    @Test
    fun blob_nameMustBeUtf8AndSafePath() {
        rejects("图像块名称 UTF-8 非法") {
            unpack(build(blobs = listOf(Blob(byteArrayOf(0xC3.toByte(), 0x28), byteArrayOf(1)))))
        }
        rejects("非法片段") { unpack(build(blobs = listOf(blob("../evil.png")))) }
        rejects("非法片段") { unpack(build(blobs = listOf(blob("a/./b.png")))) }
        rejects("禁止绝对路径") { unpack(build(blobs = listOf(blob("/etc/x.png")))) }
        rejects("禁止绝对路径") { unpack(build(blobs = listOf(blob("\\x.png")))) }
        rejects("非法字符") { unpack(build(blobs = listOf(blob("C:/x.png")))) }
        rejects("非法字符") { unpack(build(blobs = listOf(blob("a\u0000.png")))) }
        rejects("路径长度") { unpack(build(blobs = listOf(blob("")))) }
    }

    @Test
    fun blob_sizeLimits() {
        rejects("图像块 'a.png' 体积超出安全限制") {
            unpack(build(blobs = listOf(Blob("a.png".toByteArray(), ByteArray(0), declaredLen = 0))))
        }
        // 声明的长度超过 64 MiB：先按上限拒绝，不会去读那么多字节
        rejects("图像块 'a.png' 体积超出安全限制") {
            unpack(build(blobs = listOf(Blob("a.png".toByteArray(), byteArrayOf(1), declaredLen = MAX_MICRORIG_FILE_BYTES + 1))))
        }
    }

    @Test
    fun blob_truncatedDataAndCrc() {
        val last = blob("s.png", byteArrayOf(6))
        rejects("图像块 's.png' 数据截断") {
            unpack(build(blobs = goodBlobs().dropLast(1) + Blob(last.name, last.data, declaredLen = 11)))
        }
        rejects("图像块 's.png' 数据截断") { unpack(build().copyOf(build().size - 1)) }
        rejects("图像块 'roi/e.png' CRC32 校验失败") {
            val b = goodBlobs()
            unpack(build(blobs = listOf(b[0], Blob(b[1].name, b[1].data, crc = b[1].crc xor 0x10L), b[2])))
        }
    }

    @Test
    fun container_totalSizeLimit() {
        val good = build()
        MicroRigContainer.unpackWithLimit(good, good.size.toLong())
        rejects("文件体积超过安全上限") { MicroRigContainer.unpackWithLimit(good, good.size - 1L) }
    }

    // ---------------- 路径规则 ----------------

    @Test
    fun relPath_rules() {
        for (ok in listOf("master.png", "roi/eye.png", "a\\b.png", "poses/happy.png", "图/立绘.png", "x".repeat(65535), "图".repeat(21845))) {
            MicroRigContainer.validateRelPath(ok)
        }
        rejects("路径长度") { MicroRigContainer.validateRelPath("") }
        rejects("路径长度") { MicroRigContainer.validateRelPath("x".repeat(65536)) }
        rejects("路径长度") { MicroRigContainer.validateRelPath("图".repeat(21846)) } // 按 UTF-8 字节数算：65538
        for (bad in listOf("a\u0000b.png", "C:/x.png", "c:x.png", "a/b:c.png")) {
            rejects("非法字符") { MicroRigContainer.validateRelPath(bad) }
        }
        for (bad in listOf("/x.png", "\\x.png", "\\\\server\\share\\x.png")) {
            rejects("禁止绝对路径") { MicroRigContainer.validateRelPath(bad) }
        }
        for (bad in listOf("../x.png", "a/../x.png", "a/./x.png", "./x.png", "a//x.png", "a/", "a\\..\\x.png", ".", "..", "a/..")) {
            rejects("非法片段") { MicroRigContainer.validateRelPath(bad) }
        }
    }

    // ---------------- 引用的图 ----------------

    @Test
    fun referencedBlobs_mustExist() {
        val m = MicroRigContainer.parseManifest(GOOD_MANIFEST)
        val all = setOf("master.png", "roi/e.png", "s.png")
        MicroRigContainer.requireReferencedBlobs(m, all)
        rejects("缺少主立绘图像块 'master.png'") { MicroRigContainer.requireReferencedBlobs(m, all - "master.png") }
        rejects("缺少 microrig 引用图像块 'roi/e.png'") { MicroRigContainer.requireReferencedBlobs(m, all - "roi/e.png") }
        rejects("缺少 microrig 引用图像块 's.png'") { MicroRigContainer.requireReferencedBlobs(m, all - "s.png") }
        // 宽高为 0 的贴片不加载，缺图也不报（同电脑端 continue）
        val zero = m.copy(roiPatches = m.roiPatches.map { it.copy(rectPx = RectPx(1, 2, 0, 4)) })
        MicroRigContainer.requireReferencedBlobs(zero, all - "roi/e.png")
        // 姿态差分图与过渡帧
        val pose = m.copy(
            poseVariants = listOf(
                PoseVariantSpec("happy", "happy", "poses/happy.png", enterClip = TransitionClipSpec(frames = listOf("clips/a.png"))),
            ),
        )
        rejects("缺少 microrig 引用图像块 'poses/happy.png'") { MicroRigContainer.requireReferencedBlobs(pose, all) }
        rejects("缺少 microrig 过渡帧图像块 'clips/a.png'") {
            MicroRigContainer.requireReferencedBlobs(pose, all + "poses/happy.png")
        }
        MicroRigContainer.requireReferencedBlobs(pose, all + "poses/happy.png" + "clips/a.png")
    }

    // ---------------- 清单 JSON ----------------

    @Test
    fun manifest_studioCamelCaseCompat() {
        // 电脑端 test_studio_v43_microrig_camel_case_manifest_compat
        val json = """{
            "schema": "soulrig.microrig.v1",
            "name": "高定微动立绘测试",
            "createdAt": "2026-12-07T06:00:00Z",
            "canvasWidth": 1536,
            "canvasHeight": 2048,
            "layerCount": 14,
            "masterFile": "master_clean.png"
        }"""
        val m = MicroRigContainer.parseManifest(json).normalizeStudioCompat("fallback-id")
        assertEquals("高定微动立绘测试", m.id)
        assertEquals("高定微动立绘测试", m.name)
        assertEquals(1536L, m.canvasWidth)
        assertEquals(2048L, m.canvasHeight)
        assertEquals("master_clean.png", m.masterImage)
        assertEquals(defaultPortraitHitRegions(), m.hitRegions)
        // id、name 都没有就用兜底
        val bare = MicroRigContainer.parseManifest("{}").normalizeStudioCompat("fallback-id")
        assertEquals("fallback-id", bare.id)
        assertEquals("fallback-id", bare.name)
        // 画布为 0 时取主立绘尺寸
        val sized = bare.withMasterSize(320, 480)
        assertEquals(320L, sized.canvasWidth)
        assertEquals(480L, sized.canvasHeight)
    }

    @Test
    fun manifest_aliasesAndDefaults() {
        val m = MicroRigContainer.parseManifest(
            """{"schemaVersion":4,"id":"camel","masterImage":"m.png","parallaxPx":[10,6],"breathAmpY":0.006,
              "roiPatches":[{"id":"iris","role":"eye_iris_l","image":"i.png","rectPx":[1,2,3,4],"featherUv":0.1,"zOrder":3,"gazeShiftPx":[8,4]},
                            {"id":"blush","role":"cheek_blush","image":"b.png","rect_px":[0,0,5,5]}],
              "springAppendages":[{"id":"tail","image":"t.png","rect_px":[0,0,10,20],"pivot_px":[5,0]}],
              "hitRegions":[{"id":"h","label":"头","rect":[0,0,1,1]}],
              "poseVariants":[{"id":"happy","action":"happy","image":"p.png","motionIds":["wave_hello"],
                               "enterClip":{"frames":["c/a.png"]},"exitClip":{"fps":30.0,"frames":["c/b.png"]}}]}""",
        )
        assertEquals(4L, m.schemaVersion)
        assertEquals("camel", m.id)
        assertEquals("", m.name)
        assertEquals("m.png", m.masterImage)
        assertEquals(0L, m.canvasWidth)
        assertEquals(Vec2(10f, 6f), m.parallaxPx)
        assertEquals(0.006f, m.breathAmpY, 1e-7f)
        assertEquals(0.0065f, m.breathAmpX, 0f) // 缺省值照 default_breath_amp_x
        assertEquals(3.8f, m.breathPeriodSec, 0f)

        val iris = m.roiPatches[0]
        assertEquals(RoiPatchRole.EyeIrisL, iris.role)
        assertEquals(RectPx(1, 2, 3, 4), iris.rectPx)
        assertEquals(0.1f, iris.featherUv, 1e-6f)
        assertEquals(3, iris.zOrder)
        assertEquals(Vec2(8f, 4f), iris.gazeShiftPx)
        val blush = m.roiPatches[1]
        assertEquals(0.085f, blush.featherUv, 0f)
        assertEquals(0, blush.zOrder)
        assertEquals(Vec2(0f, 0f), blush.gazeShiftPx)

        val tail = m.springAppendages[0]
        assertEquals(Vec2(5f, 0f), tail.pivotPx)
        assertEquals(Vec2(0f, 1f), tail.tipDir)
        assertEquals(1.75f, tail.freqHz, 0f)
        assertEquals(0.38f, tail.dampingRatio, 0f)
        assertEquals(6.5f, tail.windAmpDeg, 0f)
        assertEquals(1.15f, tail.parallaxScale, 0f)
        assertEquals(0, tail.zOrder)

        val hit = m.hitRegions[0]
        assertNull(hit.motionId)
        assertTrue(hit.whispers.isEmpty())

        val pose = m.poseVariants[0]
        assertEquals(listOf("wave_hello"), pose.motionIds)
        assertEquals("", pose.label)
        val enter = pose.enterClip!!
        assertEquals(24f, enter.fps, 0f) // 缺省 default_clip_fps
        assertEquals(listOf("c/a.png"), enter.frames)
        assertEquals(30f, pose.exitClip!!.fps, 0f)

        // 全部缺省
        val empty = MicroRigContainer.parseManifest("{}")
        assertEquals(MicroRigManifest(), empty)
        assertEquals(1L, empty.schemaVersion)
        assertEquals("master.png", empty.masterImage)
        assertEquals(0.0052f, empty.breathAmpY, 0f)
        assertEquals(Vec2(13.5f, 8.5f), empty.parallaxPx)

        // 可空字段写 null 没问题；motion_id 没有 camelCase 别名，motionId 被忽略
        val nul = MicroRigContainer.parseManifest(
            """{"hit_regions":[{"id":"h","label":"l","rect":[0,0,1,1],"motion_id":null,"motionId":"ignored"}],
               "pose_variants":[{"id":"p","action":"a","image":"p.png","enter_clip":null}]}""",
        )
        assertNull(nul.hitRegions[0].motionId)
        assertNull(nul.poseVariants[0].enterClip)
    }

    @Test
    fun manifest_strictLikeSerde() {
        fun parse(json: String): MicroRigManifest = MicroRigContainer.parseManifest(json)
        // 正名和别名同时出现
        rejects("重复") { parse("""{"canvas_width":1,"canvasWidth":2}""") }
        rejects("重复") { parse("""{"master_image":"a.png","masterFile":"b.png"}""") }
        rejects("重复") { parse("""{"roi_patches":[],"roiPatches":[]}""") }
        // 未知贴片角色（角色只认 snake_case）
        rejects("未知的贴片角色") { parse(roiJson(role = "eye_wink")) }
        rejects("未知的贴片角色") { parse(roiJson(role = "eyeClosed")) }
        // 挂件没有 camelCase 别名：只写 rectPx 等于缺 rect_px
        rejects("缺少字段 `rect_px`") {
            parse("""{"spring_appendages":[{"id":"s","image":"s.png","rectPx":[0,0,1,1],"pivot_px":[0,0]}]}""")
        }
        rejects("缺少字段 `pivot_px`") {
            parse("""{"spring_appendages":[{"id":"s","image":"s.png","rect_px":[0,0,1,1]}]}""")
        }
        // 必填字段
        rejects("缺少字段 `id`") { parse("""{"roi_patches":[{"role":"eye_closed","image":"e.png","rect_px":[0,0,1,1]}]}""") }
        rejects("缺少字段 `label`") { parse("""{"hit_regions":[{"id":"h","rect":[0,0,1,1]}]}""") }
        rejects("缺少字段 `frames`") { parse("""{"pose_variants":[{"id":"p","action":"a","image":"p.png","exit_clip":{}}]}""") }
        // 类型
        rejects("应为 0..4294967295 的整数") { parse(roiJson(rect = "[1.5,0,1,1]")) }
        rejects("应为 0..4294967295 的整数") { parse(roiJson(rect = "[-1,0,1,1]")) }
        rejects("应为 0..4294967295 的整数") { parse("""{"canvas_width":4294967296}""") }
        rejects("应正好 4 个整数") { parse(roiJson(rect = "[1,2,3]")) }
        rejects("应正好 4 个数") { parse("""{"hit_regions":[{"id":"h","label":"l","rect":[0,0,1]}]}""") }
        rejects("应正好 2 个数") { parse("""{"parallax_px":[1,2,3]}""") }
        rejects("应为字符串") { parse("""{"id":5}""") }
        rejects("应为字符串") { parse("""{"master_image":null}""") }
        rejects("应为 32 位整数") { parse(roiJson(extra = ""","z_order":2147483648""")) }
        rejects("应为 32 位整数") { parse(roiJson(extra = ""","z_order":1.0""")) }
        rejects("应为数字") { parse("""{"breath_amp_y":"0.1"}""") }
        rejects("应为数组") { parse("""{"roi_patches":{}}""") }
        rejects("应为对象") { parse("""{"roi_patches":[1]}""") }
        // JSON 整体
        rejects("清单根节点应为对象") { parse("[]") }
        rejects("末尾有多余字符") { parse("{} x") }
        rejects("解析容器清单 JSON 失败") { parse("") }
        // 不认识的字段忽略
        assertEquals(MicroRigManifest(), parse("""{"layerCount":14,"createdAt":"x"}"""))
    }

    // ---------------- 其他检查 ----------------

    @Test
    fun readBounded_limits() {
        assertArrayEquals(byteArrayOf(1, 2, 3), MicroRigContainer.readBounded(ByteArrayInputStream(byteArrayOf(1, 2, 3)), 3))
        rejects("文件体积超过安全上限") { MicroRigContainer.readBounded(ByteArrayInputStream(ByteArray(4)), 3) }
        rejects("目标文件为空") { MicroRigContainer.readBounded(ByteArrayInputStream(ByteArray(0)), 3) }
        // 比读缓冲大的流也按累计字节数判
        rejects("文件体积超过安全上限") { MicroRigContainer.readBounded(ByteArrayInputStream(ByteArray(200_000)), 150_000) }
        assertEquals(200_000, MicroRigContainer.readBounded(ByteArrayInputStream(ByteArray(200_000)), 200_000).size)
    }

    @Test
    fun imageSizeAndDecodeSample() {
        MicroRigContainer.checkImageSize(1, 1)
        MicroRigContainer.checkImageSize(8192, 8192)
        rejects("舞台图像尺寸超出安全范围: 8193x10") { MicroRigContainer.checkImageSize(8193, 10) }
        rejects("舞台图像尺寸超出安全范围") { MicroRigContainer.checkImageSize(10, 8193) }
        rejects("读不出尺寸") { MicroRigContainer.checkImageSize(-1, -1) }
        rejects("读不出尺寸") { MicroRigContainer.checkImageSize(0, 5) }
        // 照 SoulStage.loadStageBitmap：高度折半后仍 ≥ 1024 才缩
        assertEquals(1, MicroRigContainer.decodeSampleFor(1))
        assertEquals(1, MicroRigContainer.decodeSampleFor(1200))
        assertEquals(1, MicroRigContainer.decodeSampleFor(2047))
        assertEquals(2, MicroRigContainer.decodeSampleFor(2048))
        assertEquals(2, MicroRigContainer.decodeSampleFor(4095))
        assertEquals(4, MicroRigContainer.decodeSampleFor(4096))
        assertEquals(8, MicroRigContainer.decodeSampleFor(8192))
        // 兜底 id 取文件名去扩展名
        assertEquals("abyssal-biolume", MicroRigContainer.fallbackIdFor("stage/abyssal-biolume.microrig"))
        assertEquals("rig", MicroRigContainer.fallbackIdFor("rig"))
        assertEquals("microrig", MicroRigContainer.fallbackIdFor(""))
    }
}

private const val GOOD_MANIFEST =
    """{"id":"t","canvas_width":64,"canvas_height":96,""" +
        """"roi_patches":[{"id":"e","role":"eye_closed","image":"roi/e.png","rect_px":[1,2,3,4]}],""" +
        """"spring_appendages":[{"id":"s","image":"s.png","rect_px":[0,0,8,8],"pivot_px":[4.0,0.0]}]}"""

private fun roiJson(role: String = "eye_closed", rect: String = "[0,0,1,1]", extra: String = ""): String =
    """{"roi_patches":[{"id":"e","role":"$role","image":"e.png","rect_px":$rect$extra}]}"""

private fun crcOf(b: ByteArray): Long = CRC32().apply { update(b) }.value

private fun le16(v: Int) = byteArrayOf((v and 0xFF).toByte(), ((v ushr 8) and 0xFF).toByte())

private fun le32(v: Long) = byteArrayOf(
    (v and 0xFF).toByte(),
    ((v ushr 8) and 0xFF).toByte(),
    ((v ushr 16) and 0xFF).toByte(),
    ((v ushr 24) and 0xFF).toByte(),
)

private fun isPng(b: ByteArray): Boolean =
    b.size > 24 && b[0] == 0x89.toByte() && b[1] == 'P'.code.toByte() && b[2] == 'N'.code.toByte() && b[3] == 'G'.code.toByte()

/** PNG 的 IHDR 宽高（第 16–23 字节，大端）。 */
private fun pngSize(b: ByteArray): Pair<Int, Int> {
    fun be32(at: Int) = ((b[at].toInt() and 0xFF) shl 24) or ((b[at + 1].toInt() and 0xFF) shl 16) or
        ((b[at + 2].toInt() and 0xFF) shl 8) or (b[at + 3].toInt() and 0xFF)
    return be32(16) to be32(20)
}
