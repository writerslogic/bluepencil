const NS = "http://www.w3.org/2000/svg";
const WIDTH = 460;
const HEIGHT = 320;
const MARGIN = { left: 50, right: 10, top: 10, bottom: 40 };
const percent = (value) => `${Math.round(value * 100)}%`;
const fixed = (digits) => (value) => value.toFixed(digits);
const MEASURES = {
  "/long_words": ["Words over six letters", percent],
  "/sentence_variation": ["Variation in sentence length", fixed(2)],
  "/sentence_words/mean": ["Words per sentence", fixed(1)],
  "/contractions": ["Contractions per 1,000 words", fixed(0)],
  "/punctuation/commas": ["Commas per 1,000 words", fixed(0)],
  "/mtld": ["Vocabulary range (MTLD)", fixed(0)],
};
const describe = (axis) => MEASURES[axis.measure] || [axis.measure, fixed(2)];

function svgElement(name, attributes = {}) {
  const node = document.createElementNS(NS, name);
  for (const [key, value] of Object.entries(attributes)) node.setAttribute(key, String(value));
  return node;
}

function paragraph(text, className) {
  const node = document.createElement("p");
  if (className) node.className = className;
  node.textContent = text;
  return node;
}

function swatch(className, text) {
  const line = document.createElement("p");
  const mark = document.createElement("span");
  mark.className = `swatch ${className}`;
  line.append(mark, text);
  return line;
}

/** Draws each passage of about 500 words among the areas of human and ChatGPT-written stories, on
 * any pair of the reference measures. */
export function createStyleChart(container) {
  const svg = svgElement("svg", { viewBox: `0 0 ${WIDTH} ${HEIGHT}`, role: "img", "aria-labelledby": "style-chart-title" });
  const side = document.createElement("div");
  side.className = "style-legend";
  const controls = document.createElement("div");
  controls.className = "style-axes";
  const across = document.createElement("select");
  const up = document.createElement("select");
  for (const [select, text] of [[across, "Across"], [up, "Up"]]) {
    const label = document.createElement("label");
    select.setAttribute("aria-label", `Measure ${text.toLowerCase()}`);
    label.append(text, select);
    controls.append(label);
  }
  const legend = document.createElement("div");
  side.append(controls, legend);
  container.append(svg, side);
  let last = null;
  let chosen = null;

  function message(text) {
    svg.replaceChildren();
    legend.replaceChildren(paragraph(text));
  }

  function options(reference) {
    if (across.options.length) return;
    for (const select of [across, up]) {
      for (const [index, axis] of reference.measures.entries()) select.add(new Option(describe(axis)[0], String(index)));
    }
    chosen = [...reference.pairs[reference.default].axes];
    [across.value, up.value] = chosen.map(String);
  }

  function choose(axis, select) {
    const value = Number(select.value);
    if (value === chosen[1 - axis]) chosen[1 - axis] = chosen[axis];
    chosen[axis] = value;
    [across.value, up.value] = chosen.map(String);
    if (last) render(last);
  }
  across.addEventListener("change", () => choose(0, across));
  up.addEventListener("change", () => choose(1, up));

  function render(result) {
    last = result;
    const reference = result.reference;
    options(reference);
    const [xi, yi] = chosen;
    const index = reference.pairs.findIndex((pair) => pair.axes.includes(xi) && pair.axes.includes(yi));
    const pair = reference.pairs[index];
    const flip = pair.axes[0] !== xi;
    const low = flip ? [pair.low[1], pair.low[0]] : pair.low;
    const high = flip ? [pair.high[1], pair.high[0]] : pair.high;
    const size = Math.round(Math.sqrt(pair.human.length));
    const density = (grid, row, column) => (flip ? grid[column * size + row] : grid[row * size + column]);
    const [xAxis, yAxis] = [reference.measures[xi], reference.measures[yi]];
    const plotWidth = WIDTH - MARGIN.left - MARGIN.right;
    const plotHeight = HEIGHT - MARGIN.top - MARGIN.bottom;
    const x = (z) => MARGIN.left + Math.min(1, Math.max(0, (z - low[0]) / (high[0] - low[0]))) * plotWidth;
    const y = (z) => HEIGHT - MARGIN.bottom - Math.min(1, Math.max(0, (z - low[1]) / (high[1] - low[1]))) * plotHeight;
    const cellWidth = plotWidth / (size - 1);
    const cellHeight = plotHeight / (size - 1);
    const [xLabel, xFormat] = describe(xAxis);
    const [yLabel, yFormat] = describe(yAxis);

    svg.replaceChildren();
    const title = svgElement("title", { id: "style-chart-title" });
    title.textContent = `${xLabel} against ${yLabel}, with the areas of human and ChatGPT stories`;
    svg.append(title);
    for (const [grid, levels, className] of [[pair.human, pair.human_levels, "human"], [pair.ai, pair.ai_levels, "ai"]]) {
      const group = svgElement("g", { class: className, "shape-rendering": "crispEdges" });
      for (let row = 0; row < size; row++) {
        for (let column = 0; column < size; column++) {
          const value = density(grid, row, column);
          if (value < levels[1]) continue;
          const zx = low[0] + (column / (size - 1)) * (high[0] - low[0]);
          const zy = low[1] + (row / (size - 1)) * (high[1] - low[1]);
          group.append(svgElement("rect", {
            x: (x(zx) - cellWidth / 2).toFixed(1),
            y: (y(zy) - cellHeight / 2).toFixed(1),
            width: (cellWidth + 0.6).toFixed(2),
            height: (cellHeight + 0.6).toFixed(2),
            "fill-opacity": value >= levels[0] ? 0.45 : 0.2,
          }));
        }
      }
      svg.append(group);
    }
    svg.append(svgElement("rect", { class: "frame", x: MARGIN.left, y: MARGIN.top, width: plotWidth, height: plotHeight }));
    for (let k = 0; k <= 4; k++) {
      const zx = low[0] + (k / 4) * (high[0] - low[0]);
      const zy = low[1] + (k / 4) * (high[1] - low[1]);
      const tx = svgElement("text", { class: "tick", x: x(zx), y: HEIGHT - MARGIN.bottom + 13, "text-anchor": "middle" });
      tx.textContent = xFormat(xAxis.mean + zx * xAxis.deviation);
      const ty = svgElement("text", { class: "tick", x: MARGIN.left - 5, y: y(zy) + 3, "text-anchor": "end" });
      ty.textContent = yFormat(yAxis.mean + zy * yAxis.deviation);
      svg.append(tx, ty);
    }
    const xName = svgElement("text", { class: "axis-label", x: MARGIN.left + plotWidth / 2, y: HEIGHT - 6, "text-anchor": "middle" });
    xName.textContent = xLabel;
    const yName = svgElement("text", { class: "axis-label", transform: `translate(11 ${MARGIN.top + plotHeight / 2}) rotate(-90)`, "text-anchor": "middle" });
    yName.textContent = yLabel;
    svg.append(xName, yName);

    const points = svgElement("g");
    for (const point of result.points) {
      const nearer = point.nearer[index];
      const dot = svgElement("circle", { class: `point ${nearer}`, cx: x(point.at[xi]).toFixed(1), cy: y(point.at[yi]).toFixed(1), r: 3.5 });
      const where = point.lines ? `Lines ${point.lines[0]}–${point.lines[1]}` : "Passage";
      const place = nearer === "ai" ? "nearer the ChatGPT stories" : nearer === "human" ? "nearer the human stories" : "outside both areas";
      const tip = svgElement("title");
      tip.textContent = `${where}, ${point.words} words: ${xFormat(point.values[xi])}, ${yFormat(point.values[yi])}; ${place}`;
      dot.append(tip);
      points.append(dot);
    }
    svg.append(points);

    const count = (kind) => result.points.filter((point) => point.nearer[index] === kind).length;
    legend.replaceChildren(
      swatch("human", "Stories by people on r/WritingPrompts"),
      swatch("ai", "Stories by ChatGPT (2023), same prompts"),
      paragraph("Darker shading holds half of each kind of story; lighter, nine in ten."),
      paragraph(result.points.length
        ? `${result.points.length} passages of about 500 words: ${count("human")} nearer the human stories, ${count("ai")} nearer the ChatGPT stories, ${count("neither")} outside both.`
        : "Write at least 250 words to place a passage."),
      paragraph(`On these two measures, a held-out ChatGPT story lay nearer the ChatGPT area than a held-out human story did ${percent(pair.auc)} of the time, and a Claude story, never fitted, ${percent(pair.auc_unseen)}. ${percent(pair.novels_closer)} of passages from 24 published novels also fall nearer the ChatGPT stories, up to ${percent(pair.novels_closer_most)} in one novel.`),
      ...(pair.novels_closer >= 0.15 ? [paragraph("On this pair, much published fiction falls in the ChatGPT area, so a place there says little.", "warning")] : []),
      paragraph("This describes style. It cannot show who or what wrote a passage."),
      paragraph("Reference stories: Ghostbuster data, Verma et al. 2024, CC BY 3.0.", "quiet"),
    );
  }

  return {
    loading() { message("Placing passages…"); },
    error(text) { message(text); },
    update(result) { render(result); },
  };
}
