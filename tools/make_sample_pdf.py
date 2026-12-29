"""生成一个 3 页、带 3 级书签和可搜索文本的最小 PDF，用于验证阅读器功能。

用法：python tools/make_sample_pdf.py
输出：tests/sample.pdf
"""

from pathlib import Path

OUT = Path(__file__).resolve().parent.parent / "tests" / "sample.pdf"

CHAPTERS = [
    ("Chapter One", "Air Conditioner Basics", "The compressor raises the refrigerant pressure."),
    ("Chapter Two", "Cooling Cycle", "The expansion valve drops the pressure again."),
    ("Chapter Three", "Maintenance", "Clean the air filter every season."),
]

objects: dict[int, str] = {
    1: "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica /Encoding /WinAnsiEncoding >>",
    2: "<< /Type /Catalog /Pages 3 0 R /Outlines 10 0 R /PageMode /UseOutlines >>",
    3: "<< /Type /Pages /Count 3 /Kids [4 0 R 5 0 R 6 0 R] >>",
    10: "<< /Type /Outlines /First 11 0 R /Last 13 0 R /Count 3 >>",
    11: "<< /Title (Chapter One) /Parent 10 0 R /Next 12 0 R /Dest [4 0 R /Fit] >>",
    12: "<< /Title (Chapter Two) /Parent 10 0 R /Prev 11 0 R /Next 13 0 R /Dest [5 0 R /Fit] >>",
    13: "<< /Title (Chapter Three) /Parent 10 0 R /Prev 12 0 R /Dest [6 0 R /Fit] >>",
}

for index, (heading, subtitle, line) in enumerate(CHAPTERS):
    page_num = 4 + index
    content_num = 7 + index
    objects[page_num] = (
        f"<< /Type /Page /Parent 3 0 R /MediaBox [0 0 595 842] "
        f"/Resources << /Font << /F1 1 0 R >> >> /Contents {content_num} 0 R >>"
    )
    stream = (
        f"BT /F1 24 Tf 72 748 Td ({heading}) Tj ET\n"
        f"BT /F1 14 Tf 72 706 Td ({subtitle}) Tj ET\n"
        f"BT /F1 12 Tf 72 674 Td ({line}) Tj ET\n"
        f"BT /F1 12 Tf 72 60 Td (Page {index + 1} of 3) Tj ET"
    )
    objects[content_num] = f"<< /Length {len(stream)} >>\nstream\n{stream}\nendstream"

buffer = bytearray(b"%PDF-1.7\n%\xe2\xe3\xcf\xd3\n")
offsets: dict[int, int] = {}
for num in sorted(objects):
    offsets[num] = len(buffer)
    buffer += f"{num} 0 obj\n{objects[num]}\nendobj\n".encode("latin-1")

xref_offset = len(buffer)
count = max(objects) + 1
buffer += f"xref\n0 {count}\n".encode("latin-1")
buffer += b"0000000000 65535 f \n"
for num in range(1, count):
    if num in offsets:
        buffer += f"{offsets[num]:010} 00000 n \n".encode("latin-1")
    else:
        buffer += b"0000000000 65535 f \n"
buffer += (
    f"trailer\n<< /Size {count} /Root 2 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n"
).encode("latin-1")

OUT.parent.mkdir(parents=True, exist_ok=True)
OUT.write_bytes(bytes(buffer))
print(f"已生成 {OUT}（{len(buffer)} 字节）")
