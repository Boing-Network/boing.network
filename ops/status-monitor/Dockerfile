# Boing status monitor. Multi-arch base (the bootnode server is arm64).
#   docker build -t boing-status ops/status-monitor
FROM node:22-alpine
WORKDIR /app
COPY package.json ./
COPY src ./src
ENV STATUS_HOST=0.0.0.0 \
    STATUS_PORT=8790 \
    STATUS_DB=/data/status.db \
    STATUS_INTERVAL=120 \
    NODE_OPTIONS=--max-old-space-size=64
RUN mkdir -p /data && chown node:node /data
USER node
VOLUME ["/data"]
EXPOSE 8790
HEALTHCHECK --interval=60s --timeout=5s CMD wget -qO- http://127.0.0.1:8790/v1/health >/dev/null || exit 1
CMD ["node", "--disable-warning=ExperimentalWarning", "src/server.mjs"]
