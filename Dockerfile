FROM python:3.11-slim

WORKDIR /app

# numpy/Pillow ship manylinux wheels — no system build deps needed on slim.
COPY requirements.txt .
RUN pip install --no-cache-dir -r requirements.txt

COPY icp.py captcha.py ratelimit.py server.py index.html ./

EXPOSE 8000

HEALTHCHECK --interval=30s --timeout=5s --retries=3 \
  CMD python -c "import urllib.request; urllib.request.urlopen('http://localhost:8000/')" || exit 1

CMD ["uvicorn", "server:app", "--host", "0.0.0.0", "--port", "8000"]
