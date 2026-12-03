# 测试

全离线，不需要微信数据：

```bash
python -m unittest discover -s tests -v
```

覆盖：SQLCipher4 密钥派生特征向量、页布局常量、图片 V0/V2 解密往返、
情感打分（含否定反转）、XML/id/表情占位符清洗、分词噪音过滤、
时间解析、数据目录解析链（环境变量优先级）、五种输出格式、增量导出状态管理、多账号（旧格式迁移/解析链优先级/账号隔离）、bot（规则校验/同义词检索/重试编排，LLM 用 mock）。

共 1353 个用例（以 `python -m pytest tests/ --collect-only` 收集数为准）。
