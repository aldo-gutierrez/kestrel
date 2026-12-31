#include <ctype.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

enum { WIDTH = 320, HEIGHT = 180, IMAGE_BYTES = WIDTH * HEIGHT * 3 };

static int camera_x, camera_y, zoom;

static float camera_scale(void) {
    return zoom > 0 ? 1.0f / 128.0f : zoom < 0 ? 1.0f / 32.0f : 1.0f / 64.0f;
}

static uint64_t float_bits(float value) {
    uint32_t bits;
    memcpy(&bits, &value, sizeof(bits));
    return bits;
}

uint64_t kbc_host_camera_x(void) { return float_bits((float)camera_x * 0.25f); }
uint64_t kbc_host_camera_y(void) { return float_bits((float)camera_y * 0.25f); }
uint64_t kbc_host_camera_scale(void) { return float_bits(camera_scale()); }

uint64_t kbc_host_write_image(uint64_t image_address) {
    const uint8_t *image = (const uint8_t *)(uintptr_t)image_address;
    FILE *file = fopen("ray_scene.ppm", "wb");
    if (!file) {
        fputs("could not open ray_scene.ppm\n", stderr);
        return 0;
    }
    int ok = fprintf(file, "P6\n%d %d\n255\n", WIDTH, HEIGHT) > 0 &&
             fwrite(image, 1, IMAGE_BYTES, file) == IMAGE_BYTES;
    if (fclose(file) != 0) ok = 0;
    if (!ok) {
        fputs("could not write ray_scene.ppm\n", stderr);
        return 0;
    }
    if (printf("Rendered ray_scene.ppm (camera %.2f, %.2f; zoom %d)\n",
               (double)camera_x * 0.25, (double)camera_y * 0.25, zoom) < 0)
        return 0;
    return 1;
}

uint64_t kbc_host_next_camera(void) {
    char line[128];
    for (;;) {
        fputs("Camera: w/a/s/d pan, +/- zoom, r reset, q quit > ", stdout);
        if (fflush(stdout) != 0) {
            fputs("could not write camera prompt\n", stderr);
            exit(1);
        }
        if (!fgets(line, sizeof(line), stdin)) {
            if (ferror(stdin)) {
                fputs("could not read camera command\n", stderr);
                exit(1);
            }
            return 0;
        }
        if (!strchr(line, '\n') && !feof(stdin)) {
            int ch;
            while ((ch = getchar()) != '\n' && ch != EOF) {}
            if (ferror(stdin)) {
                fputs("could not read camera command\n", stderr);
                exit(1);
            }
            fputs("Enter one command.\n", stdout);
            continue;
        }
        char *command = line;
        while (isspace((unsigned char)*command)) ++command;
        char key = *command;
        if (key) ++command;
        while (isspace((unsigned char)*command)) ++command;
        if (*command) {
            fputs("Enter one command.\n", stdout);
            continue;
        }
        switch (key) {
            case 'q': return 0;
            case 'a': if (camera_x > -64) --camera_x; else break; return 1;
            case 'd': if (camera_x < 64) ++camera_x; else break; return 1;
            case 'w': if (camera_y < 64) ++camera_y; else break; return 1;
            case 's': if (camera_y > -64) --camera_y; else break; return 1;
            case '+': if (zoom < 1) ++zoom; else break; return 1;
            case '-': if (zoom > -1) --zoom; else break; return 1;
            case 'r': camera_x = camera_y = zoom = 0; return 1;
            default: break;
        }
        fputs("Unknown command or camera limit reached.\n", stdout);
    }
}

#ifndef KBC_SCENE_HOST
#include <math.h>

typedef struct {
    float x, y, z, shadow_x, shadow_y;
    float red, green, blue;
} Sphere;

static const Sphere spheres[] = {
    {-0.9f, -0.05f, -3.2f, -2.1f, -1.25f, 235.0f, 55.0f, 50.0f},
    {0.0f, 0.05f, -4.2f, -0.95f, -0.9f, 45.0f, 210.0f, 90.0f},
    {0.9f, -0.05f, -5.2f, 0.2f, -0.75f, 50.0f, 105.0f, 240.0f},
};

static void render(uint8_t image[IMAGE_BYTES]) {
    float scale = camera_scale();
    float ox = (float)camera_x * 0.25f;
    float oy = (float)camera_y * 0.25f;
    for (unsigned y = 0; y < HEIGHT; ++y) {
        float py = (89.5f - (float)y) * scale + oy;
        for (unsigned x = 0; x < WIDTH; ++x) {
            float px = ((float)x - 159.5f) * scale + ox;
            float red = 76.0f, green = 89.0f, blue = 115.0f;
            for (size_t i = 0; i < 3; ++i) {
                /* Squared perpendicular distance to the directional light ray. */
                float dx = px - spheres[i].shadow_x;
                float dy = py - spheres[i].shadow_y;
                float projection = (dx + dy) * 0.25f;
                float distance = (dx * dx + dy * dy) - (projection * projection) * 0.8888889f;
                if (distance < 0.64f) {
                    red = 30.0f; green = 35.0f; blue = 46.0f;
                }
            }
            float depth = -8.0f;
            for (size_t i = 0; i < 3; ++i) {
                float dx = px - spheres[i].x;
                float dy = py - spheres[i].y;
                float disc = 0.64f - (dx * dx + dy * dy);
                if (disc <= 0.0f) continue;
                float nz = sqrtf(disc);
                float front = spheres[i].z + nz;
                if (front <= depth) continue;
                depth = front;
                float dot = ((dx * 0.23570226f + dy * 0.23570226f) +
                             nz * 0.94280905f) * 1.25f;
                float light = fminf(1.0f, 0.3f + 0.7f * fmaxf(dot, 0.0f));
                red = spheres[i].red * light;
                green = spheres[i].green * light;
                blue = spheres[i].blue * light;
            }
            size_t offset = ((size_t)y * WIDTH + x) * 3;
            image[offset] = (uint8_t)red;
            image[offset + 1] = (uint8_t)green;
            image[offset + 2] = (uint8_t)blue;
        }
    }
}

int main(void) {
    uint8_t *image = malloc(IMAGE_BYTES);
    if (!image) {
        fputs("could not allocate image\n", stderr);
        return 1;
    }
    do {
        render(image);
        if (!kbc_host_write_image((uint64_t)(uintptr_t)image)) {
            free(image);
            return 1;
        }
    } while (kbc_host_next_camera());
    free(image);
    return 0;
}
#endif
