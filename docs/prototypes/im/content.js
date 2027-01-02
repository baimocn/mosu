window.scenes = {
  chat: `
    <div class="user">
      <p>周六早上从学校出发，去老城区看南门街、钟楼和河埠头，周日下午回来。帮我把这次周末考察排成一条时间线，别排太赶。</p>
    </div>
    <div class="reply">
      <p>可以。我先按“周六去程与老城步行、周日补拍与返程”来排。去程坐公交，回程呢？</p>
    </div>
    <div class="user">
      <p>去程公交，回来打车。中午在南门街附近吃饭，最好留点机动时间。</p>
    </div>
    <div class="reply">
      <p>明白，我会把交通、地点和停留时长分开写，午饭和临时停留各留一段机动时间。</p>
    </div>
    <div class="user">
      <p>再帮我加一份出发前要带的东西，方便当天核对。</p>
    </div>
    <div class="reply">
      <p><strong>收到。</strong>我先核对公交班次和开放时间，再把行程与携带清单一起整理进考察时间线.md。</p>
      <p><button data-go="run">开始核对</button></p>
    </div>
  `,
  run: `
    <div class="user">
      <p>先按周六公交去、周日打车回，中午在南门街附近吃饭来核对。</p>
    </div>
    <div class="steps">
      <details open>
        <summary><strong>核对考察时间线</strong> <small>进行中</small></summary>
        <p><strong>周六 08:30</strong> 学校集合，乘 17 路去南门街。</p>
        <p><strong>周六 10:00</strong> 南门街步行考察，预留 90 分钟。</p>
        <p><strong>周六 12:10</strong> 附近午饭，机动 40 分钟。</p>
        <p><strong>周日 16:30</strong> 河埠头打车返校，预计 17:20 到。</p>
      </details>
      <details>
        <summary><strong>待核对</strong> <small>2 项</small></summary>
        <p>17 路周六首班与换乘站。</p>
        <p>钟楼、河埠头的开放时段。</p>
      </details>
    </div>
    <div class="reply">
      <p>已经排好行程，正在核对公交班次和开放时间。</p>
      <p><small>核对完成后，我会列出写入前需要确认的内容。</small></p>
      <p><button data-go="ask">下一步</button> <button data-go="chat">返回修改</button></p>
    </div>
  `,
  ask: `
    <div class="user">
      <p>核对完就整理成考察时间线.md，内容一眼能看懂。</p>
    </div>
    <div class="steps">
      <details open>
        <summary><strong>写入前确认</strong> <small>待确认</small></summary>
        <p><strong>文件</strong> 考察时间线.md</p>
        <p><strong>内容</strong> 两天行程、交通安排、机动时间、携带清单</p>
        <p><strong>核对结果</strong> 17 路首班来得及，钟楼与河埠头周末正常开放</p>
      </details>
    </div>
    <div class="reply">
      <p>已核对完，可以写入。<strong>是否确认创建并保存考察时间线.md？</strong></p>
      <p><small>仅允许本次创建文件 · 示例不会写入磁盘</small></p>
      <button data-go="diff">预览文件</button><div class="actions"><button class="file" data-go="preview">仅允许这一次</button>
      <button data-go="decline">暂不写入</button></div>
    </div>
  `,
  preview: `
    <div class="user">
      <p>确认写入，整理好后把变更给我看一眼。</p>
    </div>
    <div class="reply">
      <p><strong>已更新考察时间线.md。</strong>文件包含两天行程、交通安排、机动时间和携带清单。</p>
      <p><small>已保存到当前工作区，共 9 个时间节点。</small></p>
    </div>
    <button class="file" data-go="diff"><strong>考察时间线.md</strong><small>查看文件</small></button>
    <div class="steps">
      <details open>
        <summary><strong>本次写入摘要</strong></summary>
        <p><strong>周六</strong> 08:30 出发，南门街 → 午饭 → 钟楼</p>
        <p><strong>周日</strong> 09:30 河埠头补拍，16:30 打车返校</p>
        <p><small>午饭与临时停留共保留 3 段机动时间。</small></p>
      </details>
    </div>
    <div class="reply">
      <p><button data-go="chat">回到对话</button></p>
    </div>
  `,
  notes: `
    <div class="user">
      <p>把周三读《城市漫游者》的划线整理成六条摘记，按主题合并重复观点，并保留页码。</p>
    </div>
    <div class="reply">
      <p>已合并重复划线，保留原句和页码，分成“街道观察”“步行节奏”“记忆与地点”三组。</p>
    </div>
    <div class="steps">
      <details open>
        <summary><strong>读书摘记</strong> <small>6 条 · 已整理</small></summary>
        <p><strong>街道观察</strong> 街道不是通道，而是让人停下来的地方。<small>p. 24</small></p>
        <p><strong>步行节奏</strong> 步速改变时，熟悉的路会重新显露细节。<small>p. 38</small></p>
        <p><strong>记忆与地点</strong> 地方感来自反复经过，也来自偶然抬头。<small>p. 57</small></p>
        <p><strong>街道观察</strong> 店面、台阶和树荫共同构成可停留的边缘。<small>p. 71</small></p>
        <p><strong>步行节奏</strong> 慢行让声音先于建筑进入注意。<small>p. 86</small></p>
        <p><strong>记忆与地点</strong> 一张旧照片能改变对街角的记忆顺序。<small>p. 103</small></p>
      </details>
    </div>
  `,
  week: `
    <div class="user">
      <p>把上午周会的待办整理出来，按负责人分组，标清今天需要确认的事项。</p>
    </div>
    <div class="reply">
      <p>已提取 4 项待办。场地清单和嘉宾时间需要今天确认，其余两项周五前完成。</p>
    </div>
    <div class="steps">
      <details open>
        <summary><strong>周会待办</strong> <small>4 项 · 待确认</small></summary>
        <p><strong>林舟 · 今天</strong> 确认周五场地布置与设备清单。</p>
        <p><strong>许宁 · 今天</strong> 回复嘉宾到场时间，更新议程。</p>
        <p><strong>陈禾 · 周五前</strong> 汇总报名名单并标注饮食备注。</p>
        <p><strong>周遥 · 周五前</strong> 导出签到二维码与现场指引。</p>
      </details>
    </div>
  `
};
