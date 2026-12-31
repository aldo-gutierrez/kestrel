use std::io::{self, Write};

pub const WIDTH: usize = 320;
pub const HEIGHT: usize = 180;
const IMAGE_BYTES: usize = WIDTH * HEIGHT * 3;

#[derive(Default)]
pub struct Camera {
    x: i32,
    y: i32,
    zoom: i32,
}

impl Camera {
    fn scale(&self) -> f32 {
        match self.zoom {
            1 => 1.0 / 128.0,
            -1 => 1.0 / 32.0,
            _ => 1.0 / 64.0,
        }
    }

    fn apply(&mut self, command: &str) -> Option<bool> {
        match command {
            "q" => return Some(false),
            "a" if self.x > -64 => self.x -= 1,
            "d" if self.x < 64 => self.x += 1,
            "w" if self.y < 64 => self.y += 1,
            "s" if self.y > -64 => self.y -= 1,
            "+" if self.zoom < 1 => self.zoom += 1,
            "-" if self.zoom > -1 => self.zoom -= 1,
            "r" => *self = Self::default(),
            _ => return None,
        }
        Some(true)
    }
}

struct Sphere {
    x: f32,
    y: f32,
    z: f32,
    shadow_x: f32,
    shadow_y: f32,
    color: [f32; 3],
}

const SPHERES: [Sphere; 3] = [
    Sphere {
        x: -0.9,
        y: -0.05,
        z: -3.2,
        shadow_x: -2.1,
        shadow_y: -1.25,
        color: [235.0, 55.0, 50.0],
    },
    Sphere {
        x: 0.0,
        y: 0.05,
        z: -4.2,
        shadow_x: -0.95,
        shadow_y: -0.9,
        color: [45.0, 210.0, 90.0],
    },
    Sphere {
        x: 0.9,
        y: -0.05,
        z: -5.2,
        shadow_x: 0.2,
        shadow_y: -0.75,
        color: [50.0, 105.0, 240.0],
    },
];

pub fn render(camera: &Camera) -> Vec<u8> {
    let mut image = vec![0; IMAGE_BYTES];
    let scale = camera.scale();
    let ox = camera.x as f32 * 0.25;
    let oy = camera.y as f32 * 0.25;
    for y in 0..HEIGHT {
        let py = (89.5 - y as f32) * scale + oy;
        for x in 0..WIDTH {
            let px = (x as f32 - 159.5) * scale + ox;
            let mut color = [76.0f32, 89.0, 115.0];
            for sphere in &SPHERES {
                // Squared perpendicular distance to the directional light ray.
                let dx = px - sphere.shadow_x;
                let dy = py - sphere.shadow_y;
                let projection = (dx + dy) * 0.25;
                let distance = (dx * dx + dy * dy) - (projection * projection) * 0.8888889;
                if distance < 0.64 {
                    color = [30.0, 35.0, 46.0];
                }
            }
            let mut depth = -8.0;
            for sphere in &SPHERES {
                let dx = px - sphere.x;
                let dy = py - sphere.y;
                let disc = 0.64 - (dx * dx + dy * dy);
                if disc <= 0.0 {
                    continue;
                }
                let nz = disc.sqrt();
                let front = sphere.z + nz;
                if front <= depth {
                    continue;
                }
                depth = front;
                let dot = ((dx * 0.23570226 + dy * 0.23570226) + nz * 0.94280905) * 1.25;
                let light = (0.3 + 0.7 * dot.max(0.0)).min(1.0);
                color = sphere.color.map(|channel| channel * light);
            }
            let offset = (y * WIDTH + x) * 3;
            for channel in 0..3 {
                image[offset + channel] = color[channel] as u8;
            }
        }
    }
    image
}

fn run() -> io::Result<()> {
    let mut camera = Camera::default();
    loop {
        let image = render(&camera);
        let mut file = std::fs::File::create("ray_scene.ppm")?;
        write!(file, "P6\n{WIDTH} {HEIGHT}\n255\n")?;
        file.write_all(&image)?;
        file.flush()?;
        println!(
            "Rendered ray_scene.ppm (camera {:.2}, {:.2}; zoom {})",
            camera.x as f32 * 0.25,
            camera.y as f32 * 0.25,
            camera.zoom
        );
        loop {
            print!("Camera: w/a/s/d pan, +/- zoom, r reset, q quit > ");
            io::stdout().flush()?;
            let mut line = String::new();
            if io::stdin().read_line(&mut line)? == 0 {
                return Ok(());
            }
            match camera.apply(line.trim()) {
                Some(true) => break,
                Some(false) => return Ok(()),
                None => println!("Unknown command or camera limit reached."),
            }
        }
    }
}

fn main() {
    if let Err(error) = run() {
        eprintln!("ray scene: {error}");
        std::process::exit(1);
    }
}
