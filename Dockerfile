FROM rust:1.89.0-bookworm AS build

RUN cargo new anybot
WORKDIR anybot
RUN rm Cargo.toml
COPY ./Cargo.toml .
COPY ./Cargo.lock ./Cargo.lock
RUN cargo build --release

RUN rm src/*.rs
COPY ./src ./src
RUN rm ./target/release/deps/anybot*
RUN cargo build --release
RUN mv target/release/anybot /bin/anybot

FROM debian:bookworm-slim
RUN apt update
RUN apt install -y libssl-dev ca-certificates
COPY --from=build /bin/anybot /bin/anybot
COPY ./bot.json ./bot.json
CMD ["/bin/anybot", "bot.json"]
