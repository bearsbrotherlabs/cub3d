use std::{
    fs,
    io::{BufRead, BufReader, Write},
    net::{TcpListener, TcpStream},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread::{self, JoinHandle},
    time::Duration,
};
use tempfile::TempDir;

pub const FILES: [&str; 4] = [
    "index.html",
    "stage.js",
    "vendor/three.webgpu.min.js",
    "vendor/three.core.min.js",
];

pub struct Site {
    pub addr: std::net::SocketAddr,
    pub root: TempDir,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}
impl Site {
    pub fn serve() -> anyhow::Result<Self> {
        // Only the public static files are present in the isolated server root.
        let root = tempfile::tempdir()?;
        fs::create_dir(root.path().join("vendor"))?;
        for file in FILES {
            fs::copy(
                format!("examples/hologram-stage/{file}"),
                root.path().join(file),
            )?;
        }
        let listener = TcpListener::bind("127.0.0.1:0")?;
        let addr = listener.local_addr()?;
        let dir = root.path().to_path_buf();
        let stop = Arc::new(AtomicBool::new(false));
        let done = stop.clone();
        let worker = thread::spawn(move || {
            let mut clients = vec![];
            for mut stream in listener.incoming().flatten() {
                if done.load(Ordering::Acquire) {
                    break;
                }
                let dir = dir.clone();
                clients.push(thread::spawn(move||->std::io::Result<()>{
                    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
                    stream.set_write_timeout(Some(Duration::from_secs(3)))?;
                    let mut input=BufReader::new(&stream);
                    let mut request=String::new();
                    input.read_line(&mut request)?;
                    for line in input.lines(){
                        if line?.is_empty(){break}
                    }
                    let path=match request.split_whitespace().nth(1){
                        Some("/")=>"index.html",
                        Some(p)=>p.strip_prefix('/').unwrap_or(""),
                        None=>return Ok(()),
                    };
                    if !FILES.contains(&path){
                        return stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                    }
                    let bytes=fs::read(dir.join(path))?;
                    let mime=if path.ends_with(".js"){"text/javascript"}else{"text/html"};
                    write!(stream,"HTTP/1.1 200 OK\r\nContent-Type: {mime}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",bytes.len())?;
                    stream.write_all(&bytes)
                }));
            }
            for client in clients {
                let _ = client.join();
            }
        });
        Ok(Self {
            root,
            addr,
            stop,
            worker: Some(worker),
        })
    }
}
impl Drop for Site {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = TcpStream::connect(self.addr);
        self.worker.take().unwrap().join().unwrap();
    }
}
