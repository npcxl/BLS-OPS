import { describe, expect, it } from "vitest";
import { automationRequest } from "./request";
import { parseSchedule, upcoming } from "./schedule";

describe("自动化时间与任务识别",()=>{
  const at=(day:number,hour:number,minute=0)=>new Date(2026,11,day,hour,minute);
  const now=at(18,14,30);
  it("识别周几和小时的边界，不把并列日期合成一次排期",()=>{
    expect(parseSchedule("每周一九点巡检",now).dueAt).toBe(+at(21,9));
    expect(parseSchedule("周一至周五上午九点检查",now).dueAt).toBe(+at(21,9));
    expect(parseSchedule("每周一、三下午五点巡检",now).dueAt).toBe(0);
    expect(parseSchedule("明天和周一下午五点巡检",now).dueAt).toBe(0);
    expect(automationRequest("检查一下今天 13:00 的日志",[],now)).toBeNull();
    expect(automationRequest("检查多一点服务",[],now)).toBeNull();
  });
  it.each([
    ["明天下午五点半更新",19,17,30],["下午五点一刻部署",18,17,15],["下周一早上九点巡检",21,9,0],
    ["每个工作日上午九点检查",21,9,0],["每周五下午三点检查",18,15,0],
    ["每天 07:00 检查",19,7,0],["每隔十五分钟检查",18,14,45],
    ["两小时后检查",18,16,30],["明晚八点巡检",19,20,0],["tomorrow at 5:30 pm",19,17,30],
    ["2026-12-20 17:08 检查",20,17,8],["每月二十号十点巡检",20,10,0],
  ] as const)("%s",(input,day,hour,minute)=>{
    expect(parseSchedule(input,now).dueAt).toBe(+at(day,hour,minute));
  });
  it.each(["2027-02-29 08:00","17:00 或 18:00","今天早上六点","明天 26:00","每隔1分钟","下周五","17:90","23:00 UTC"])("歧义或非法时间不直接排期 %s",(text)=>{
    expect(parseSchedule(text,now).dueAt).toBe(0);
  });
  it("避免把 IP、询问和日志检查变成部署",()=>{
    expect(automationRequest("检查 127.0.0.1:8080",[],now)).toBeNull();
    expect(automationRequest("怎么定时部署",[],now)).toBeNull();
    expect(automationRequest("每天五点检查发布日志",[],now)?.patch.kind).toBe("check");
    const job=automationRequest("明天下午五点部署 https://example.org/demo.git 到 /opt/app/dist",[],now);
    expect(job?.patch).toMatchObject({kind:"deploy",source:"git",target:"/opt/app/dist",repo:"https://example.org/demo.git"});
  });
  it("月末日期不会从 31 日漂移到 28 日，遵守截止时间",()=>{
    const start=+new Date(2027,0,31,9);
    const rule={frequency:"monthly" as const, minutes:60,until:+new Date(2027,3,1)};
    expect(upcoming(start,rule,6).map((value)=>new Date(value).getDate())).toEqual([31,28,31]);
  });
});
