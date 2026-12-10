// The Sled Run rig. momokaya-brand brand/animation/sled-run/derive.py writes this file from rig.toml beside it. Edit those, not this file.

package ee.dogsled.android.designsystem.components

import ee.dogsled.android.R

internal object SledRig {
    /** The duo, in scene units. */
    const val WIDTH = 220.0f
    const val HEIGHT = 137.52f

    /** How far the runners sit above the ground line, in scene units. */
    const val GROUND = 2.0f

    val spray =
        SledSpray(
            x = 205.63f,
            y = 135.23f,
            travelX = 34.0f,
            travelY = -18.0f,
            period = 0.8f,
            radii = listOf(2.4f, 1.6f, 2.0f, 1.4f, 2.2f),
        )

    /** The nodes in drawing order. A parent comes before its children. */
    val nodes =
        listOf(
            // sled
            SledNode(
                parent = null,
                art = null,
                pivotX = 181.95f,
                pivotY = 136.05f,
                turn =
                    SledWave(
                        amplitude = 2.0f,
                        period = 0.7f,
                        phase = 0.0f,
                    ),
                lift =
                    SledWave(
                        amplitude = 2.61f,
                        period = 0.7f,
                        phase = 1.2f,
                    ),
            ),
            // kaya-tail
            SledNode(
                parent = 0,
                art =
                    SledArt(
                        image = R.drawable.sled_kaya_tail,
                        x = 173.78f,
                        y = 69.09f,
                        width = 43.28f,
                        height = 51.28f,
                    ),
                pivotX = 183.9f,
                pivotY = 114.0f,
                turn =
                    SledWave(
                        amplitude = 12.0f,
                        period = 0.6f,
                        phase = 0.0f,
                    ),
                lift = null,
            ),
            // body
            SledNode(
                parent = 0,
                art =
                    SledArt(
                        image = R.drawable.sled_body,
                        x = 0.0f,
                        y = 37.73f,
                        width = 220.0f,
                        height = 99.79f,
                    ),
                pivotX = 0.0f,
                pivotY = 0.0f,
                turn = null,
                lift = null,
            ),
            // momo-head
            SledNode(
                parent = 0,
                art = null,
                pivotX = 65.17f,
                pivotY = 72.84f,
                turn =
                    SledWave(
                        amplitude = 4.0f,
                        period = 1.4f,
                        phase = 0.0f,
                    ),
                lift = null,
            ),
            // momo-ear-left
            SledNode(
                parent = 3,
                art =
                    SledArt(
                        image = R.drawable.sled_momo_ear_left,
                        x = 40.67f,
                        y = 0.16f,
                        width = 18.46f,
                        height = 24.5f,
                    ),
                pivotX = 49.49f,
                pivotY = 17.8f,
                turn =
                    SledWave(
                        amplitude = 10.0f,
                        period = 0.45f,
                        phase = 0.0f,
                    ),
                lift = null,
            ),
            // momo-ear-right
            SledNode(
                parent = 3,
                art =
                    SledArt(
                        image = R.drawable.sled_momo_ear_right,
                        x = 63.86f,
                        y = 0.0f,
                        width = 21.89f,
                        height = 27.93f,
                    ),
                pivotX = 74.48f,
                pivotY = 20.09f,
                turn =
                    SledWave(
                        amplitude = 9.0f,
                        period = 0.45f,
                        phase = 1.2f,
                    ),
                lift = null,
            ),
            // momo-face
            SledNode(
                parent = 3,
                art =
                    SledArt(
                        image = R.drawable.sled_momo_head,
                        x = 28.42f,
                        y = 12.41f,
                        width = 66.31f,
                        height = 59.12f,
                    ),
                pivotX = 0.0f,
                pivotY = 0.0f,
                turn = null,
                lift = null,
            ),
            // kaya-head
            SledNode(
                parent = 0,
                art = null,
                pivotX = 137.85f,
                pivotY = 71.54f,
                turn =
                    SledWave(
                        amplitude = 4.0f,
                        period = 1.4f,
                        phase = 1.6f,
                    ),
                lift = null,
            ),
            // kaya-ear-left
            SledNode(
                parent = 7,
                art =
                    SledArt(
                        image = R.drawable.sled_kaya_ear_left,
                        x = 110.73f,
                        y = 0.16f,
                        width = 16.82f,
                        height = 24.83f,
                    ),
                pivotX = 118.25f,
                pivotY = 18.13f,
                turn =
                    SledWave(
                        amplitude = 10.0f,
                        period = 0.5f,
                        phase = 0.5f,
                    ),
                lift = null,
            ),
            // kaya-ear-right
            SledNode(
                parent = 7,
                art =
                    SledArt(
                        image = R.drawable.sled_kaya_ear_right,
                        x = 136.05f,
                        y = 0.0f,
                        width = 21.72f,
                        height = 30.87f,
                    ),
                pivotX = 147.48f,
                pivotY = 21.89f,
                turn =
                    SledWave(
                        amplitude = 9.0f,
                        period = 0.5f,
                        phase = 1.8f,
                    ),
                lift = null,
            ),
            // kaya-face
            SledNode(
                parent = 7,
                art =
                    SledArt(
                        image = R.drawable.sled_kaya_head,
                        x = 100.94f,
                        y = 8.17f,
                        width = 64.19f,
                        height = 65.98f,
                    ),
                pivotX = 0.0f,
                pivotY = 0.0f,
                turn = null,
                lift = null,
            ),
            // kaya-scarf-upper
            SledNode(
                parent = 0,
                art = null,
                pivotX = 158.75f,
                pivotY = 60.1f,
                turn =
                    SledWave(
                        amplitude = 7.0f,
                        period = 0.6f,
                        phase = 0.0f,
                    ),
                lift = null,
            ),
            // kaya-scarf-upper-tip
            SledNode(
                parent = 11,
                art =
                    SledArt(
                        image = R.drawable.sled_kaya_scarf_upper_tip,
                        x = 185.21f,
                        y = 37.89f,
                        width = 29.89f,
                        height = 15.68f,
                    ),
                pivotX = 186.84f,
                pivotY = 47.36f,
                turn =
                    SledWave(
                        amplitude = 10.0f,
                        period = 0.6f,
                        phase = -1.2f,
                    ),
                lift = null,
            ),
            // kaya-scarf-upper-root
            SledNode(
                parent = 11,
                art =
                    SledArt(
                        image = R.drawable.sled_kaya_scarf_upper,
                        x = 155.81f,
                        y = 40.18f,
                        width = 31.03f,
                        height = 22.38f,
                    ),
                pivotX = 0.0f,
                pivotY = 0.0f,
                turn = null,
                lift = null,
            ),
            // kaya-scarf-lower
            SledNode(
                parent = 0,
                art = null,
                pivotX = 158.75f,
                pivotY = 65.0f,
                turn =
                    SledWave(
                        amplitude = 7.0f,
                        period = 0.6f,
                        phase = 1.0f,
                    ),
                lift = null,
            ),
            // kaya-scarf-lower-tip
            SledNode(
                parent = 14,
                art =
                    SledArt(
                        image = R.drawable.sled_kaya_scarf_lower_tip,
                        x = 186.84f,
                        y = 52.59f,
                        width = 32.99f,
                        height = 14.54f,
                    ),
                pivotX = 188.48f,
                pivotY = 60.92f,
                turn =
                    SledWave(
                        amplitude = 10.0f,
                        period = 0.6f,
                        phase = -0.2f,
                    ),
                lift = null,
            ),
            // kaya-scarf-lower-root
            SledNode(
                parent = 14,
                art =
                    SledArt(
                        image = R.drawable.sled_kaya_scarf_lower,
                        x = 155.81f,
                        y = 55.69f,
                        width = 32.67f,
                        height = 14.86f,
                    ),
                pivotX = 0.0f,
                pivotY = 0.0f,
                turn = null,
                lift = null,
            ),
            // momo-scarf
            SledNode(
                parent = 0,
                art =
                    SledArt(
                        image = R.drawable.sled_momo_scarf,
                        x = 41.32f,
                        y = 60.43f,
                        width = 48.34f,
                        height = 21.89f,
                    ),
                pivotX = 0.0f,
                pivotY = 0.0f,
                turn = null,
                lift = null,
            ),
            // kaya-scarf
            SledNode(
                parent = 0,
                art =
                    SledArt(
                        image = R.drawable.sled_kaya_scarf,
                        x = 114.33f,
                        y = 57.82f,
                        width = 44.59f,
                        height = 22.21f,
                    ),
                pivotX = 0.0f,
                pivotY = 0.0f,
                turn = null,
                lift = null,
            ),
        )
}
