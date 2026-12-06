# soundsim — image de production
# Le serveur cible des Xeon Ivy Bridge (AVX, sans AVX2/FMA) : on compile en x86-64-v2.
FROM rust:1-bookworm AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
ENV RUSTFLAGS="-C target-cpu=x86-64-v2"
RUN cargo build --release -p soundsim-server

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends poppler-utils tesseract-ocr tesseract-ocr-eng tesseract-ocr-fra tesseract-ocr-deu tesseract-ocr-ita tesseract-ocr-spa libvulkan1 ca-certificates \
    && rm -rf /var/lib/apt/lists/* && useradd -u 1000 -m soundsim && mkdir -p /data && chown soundsim /data
COPY --from=build /src/target/release/soundsim-server /usr/local/bin/soundsim-server
COPY web /app/web
ENV SOUNDSIM_DATA=/data SOUNDSIM_WEB=/app/web SOUNDSIM_ADDR=0.0.0.0:8080 RUST_LOG=info
USER soundsim
VOLUME /data
EXPOSE 8080
CMD ["soundsim-server"]
