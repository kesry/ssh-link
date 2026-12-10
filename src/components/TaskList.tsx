export function TaskList() {
  return (
    <div className="tasklist">
      <div className="panel-head">
        <span className="panel-title">⇅ 任务列表</span>
      </div>
      <div className="task-body">
        <div className="task-empty">暂无任务</div>
      </div>
      <div className="sftp-status">SFTP: /</div>
    </div>
  );
}
