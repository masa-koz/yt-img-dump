use anyhow::{anyhow, bail};
use image::{DynamicImage, ImageFormat, RgbImage};
use rsmpeg::avcodec::AVCodecContext;
use rsmpeg::avformat::{AVFormatContextInput, AVInputFormat};
use rsmpeg::avutil::{AVFrame, AVImage};
use rsmpeg::error::RsmpegError;
use rsmpeg::ffi::{AV_PIX_FMT_RGB24, AVMEDIA_TYPE_VIDEO, SWS_BILINEAR};
use rsmpeg::swscale::SwsContext;
use std::ffi::CString;
use std::io::Cursor;
use std::process::{Command, Stdio};

fn main() -> anyhow::Result<()> {
    let child = Command::new("yt-dlp")
        .arg("-f")
        .arg("230")
        .arg("-g")
        .arg("https://www.youtube.com/watch?v=slOgQojt8w8")
        .stdout(Stdio::piped())
        .spawn()
        .expect("Failed to start yt-dlp command");
    let output = child.wait_with_output().expect("Failed to read stdout");
    let url = CString::new(String::from_utf8_lossy(&output.stdout).trim().to_string())?;
    eprintln!("Downloading from URL: {:?}", url);

    let mut input_context = AVFormatContextInput::builder()
        .url(url.as_c_str())
        .format(&AVInputFormat::find(c"hls").unwrap())
        .open()?;
    let (video_stream_index, decoder) =
        input_context.find_best_stream(AVMEDIA_TYPE_VIDEO)?.unwrap();
    let mut dec_ctx = {
        let video_stream = input_context
            .streams()
            .get(video_stream_index)
            .expect("stream not found");
        let codecpar = video_stream.codecpar();
        let mut dec_ctx = AVCodecContext::new(&decoder);
        dec_ctx.apply_codecpar(&codecpar)?;
        dec_ctx.set_pkt_timebase(video_stream.time_base);
        if let Some(framerate) = video_stream.guess_framerate() {
            dec_ctx.set_framerate(framerate);
        }
        dec_ctx
            .open(None)
            .map_err(|e| anyhow!("Failed to open decoder context: {:?}", e))?;
        dec_ctx
    };

    let src_w = dec_ctx.width;
    let src_h = dec_ctx.height;
    let src_format = dec_ctx.pix_fmt;
    let dst_w = src_w;
    let dst_h = src_h;

    let mut sws = SwsContext::get_context(
        src_w,
        src_h,
        src_format,
        dst_w,
        dst_h,
        AV_PIX_FMT_RGB24,
        SWS_BILINEAR,
        None,
        None,
        None,
    )
    .ok_or_else(|| anyhow!("Failed to create scaler context"))?;

    let dst_img = AVImage::new(AV_PIX_FMT_RGB24, dst_w, dst_h, 1)
        .ok_or_else(|| anyhow!("Failed to create destination image"))?;
    let mut dst = AVFrame::new();
    dst.data_mut().clone_from(dst_img.data());
    dst.linesize_mut().clone_from(dst_img.linesizes());
    dst.set_format(AV_PIX_FMT_RGB24);
    dst.set_width(dst_w);
    dst.set_height(dst_h);

    let mut frame_index = 0;
    loop {
        let packet = match input_context.read_packet() {
            Ok(Some(packet)) => packet,
            Ok(None) => break,
            Err(e) => bail!("Error reading packet: {:?}", e),
        };

        if packet.stream_index == video_stream_index.try_into()? {
            dec_ctx.send_packet(Some(&packet))?;
            loop {
                let frame = match dec_ctx.receive_frame() {
                    Ok(frame) => frame,
                    Err(RsmpegError::DecoderDrainError) | Err(RsmpegError::DecoderFlushedError) => {
                        break;
                    }
                    Err(e) => bail!("Error receiving frame: {:?}", e),
                };
                sws.scale_frame(&frame, 0, src_h, &mut dst)?;
                let dynamic_image = into_dynamic_image(&mut dst);
                let mut buffer: Vec<u8> = Vec::new();
                dynamic_image.write_to(&mut Cursor::new(&mut buffer), ImageFormat::Png)?;
                std::fs::write(format!("frame_{:05}.png", frame_index), &buffer)?;
                frame_index += 1;
            }
        }
    }
    anyhow::Ok(())
}

fn into_dynamic_image(rgb_frame: &mut AVFrame) -> DynamicImage {
    let width = rgb_frame.width as u32;
    let height = rgb_frame.height as u32;
    let bytes = rgb_frame.image_get_buffer_size(1).unwrap() as usize;
    let data = unsafe { std::slice::from_raw_parts(rgb_frame.data[0], bytes) };
    let stride = rgb_frame.linesize_mut()[0] as usize;

    let mut buffer = Vec::with_capacity((width * height * 3) as usize);

    for y in 0..height {
        let row_start = (y as usize) * stride;
        let row_end = row_start + (width as usize * 3);
        buffer.extend_from_slice(&data[row_start..row_end]);
    }

    let rgb_image = RgbImage::from_raw(width, height, buffer).unwrap();
    DynamicImage::ImageRgb8(rgb_image)
}
